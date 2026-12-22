/** A call's pictures in the window: what arrives over the channel, and a
 * canvas that draws it. The frames are I420, so the colour conversion is
 * the GPU's where WebGL is there, and a plain loop where it is not. */

export interface Picture {
  /** This side's camera, for the self-view. */
  own: boolean;
  /** In a voice room, whose picture it is, as their `RoomPerson.video`. */
  from: string | null;
  width: number;
  height: number;
  /** The Y plane, then U, then V. */
  data: Uint8Array;
}

/** One message off the channel: a byte for whose camera, the width and the
 * height as big-endian 16-bit numbers, a length byte and that many bytes of
 * whose picture it is, then the planes. */
export function readPicture(buffer: ArrayBuffer): Picture | null {
  if (buffer.byteLength < 6) return null;
  const view = new DataView(buffer);
  const width = view.getUint16(1);
  const height = view.getUint16(3);
  const named = view.getUint8(5);
  if (buffer.byteLength < 6 + named) return null;
  const from = named > 0 ? new TextDecoder().decode(new Uint8Array(buffer, 6, named)) : null;
  const data = new Uint8Array(buffer, 6 + named);
  const chroma = Math.ceil(width / 2) * Math.ceil(height / 2);
  if (width === 0 || height === 0 || data.length < width * height + 2 * chroma) return null;
  return { own: view.getUint8(0) === 1, from, width, height, data };
}

export interface Renderer {
  draw(picture: Picture): void;
  dispose(): void;
}

const VERTEX = `
attribute vec2 position;
varying vec2 at;
void main() {
  at = vec2((position.x + 1.0) / 2.0, (1.0 - position.y) / 2.0);
  gl_Position = vec4(position, 0.0, 1.0);
}`;

// BT.601, studio range: what libvpx gives.
const FRAGMENT = `
precision mediump float;
varying vec2 at;
uniform sampler2D y;
uniform sampler2D u;
uniform sampler2D v;
void main() {
  float l = 1.164 * (texture2D(y, at).r - 0.0625);
  float cb = texture2D(u, at).r - 0.5;
  float cr = texture2D(v, at).r - 0.5;
  gl_FragColor = vec4(l + 1.596 * cr, l - 0.392 * cb - 0.813 * cr, l + 2.017 * cb, 1.0);
}`;

/** Draws pictures on `canvas`, sized to each picture; CSS scales it. */
export function rendererFor(canvas: HTMLCanvasElement): Renderer {
  return webgl(canvas) ?? plain(canvas);
}

function webgl(canvas: HTMLCanvasElement): Renderer | null {
  const gl = canvas.getContext("webgl", { antialias: false, alpha: false });
  if (gl === null || gl.isContextLost()) return null;
  const shader = (kind: number, source: string) => {
    const made = gl.createShader(kind);
    if (made === null) return null;
    gl.shaderSource(made, source);
    gl.compileShader(made);
    return gl.getShaderParameter(made, gl.COMPILE_STATUS) ? made : null;
  };
  const vertex = shader(gl.VERTEX_SHADER, VERTEX);
  const fragment = shader(gl.FRAGMENT_SHADER, FRAGMENT);
  const program = gl.createProgram();
  if (vertex === null || fragment === null || program === null) return null;
  gl.attachShader(program, vertex);
  gl.attachShader(program, fragment);
  gl.linkProgram(program);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) return null;
  gl.useProgram(program);

  const quad = gl.createBuffer();
  gl.bindBuffer(gl.ARRAY_BUFFER, quad);
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]), gl.STATIC_DRAW);
  const position = gl.getAttribLocation(program, "position");
  gl.enableVertexAttribArray(position);
  gl.vertexAttribPointer(position, 2, gl.FLOAT, false, 0, 0);

  const textures = ["y", "u", "v"].map((name, unit) => {
    const texture = gl.createTexture();
    gl.activeTexture(gl.TEXTURE0 + unit);
    gl.bindTexture(gl.TEXTURE_2D, texture);
    for (const wrap of [gl.TEXTURE_WRAP_S, gl.TEXTURE_WRAP_T]) {
      gl.texParameteri(gl.TEXTURE_2D, wrap, gl.CLAMP_TO_EDGE);
    }
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    gl.uniform1i(gl.getUniformLocation(program, name), unit);
    return texture;
  });
  gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);

  return {
    draw({ width, height, data }) {
      if (canvas.width !== width || canvas.height !== height) {
        canvas.width = width;
        canvas.height = height;
      }
      gl.viewport(0, 0, width, height);
      const cw = Math.ceil(width / 2);
      const ch = Math.ceil(height / 2);
      const planes: [number, number, number][] = [
        [0, width, height],
        [width * height, cw, ch],
        [width * height + cw * ch, cw, ch],
      ];
      planes.forEach(([start, w, h], unit) => {
        gl.activeTexture(gl.TEXTURE0 + unit);
        gl.bindTexture(gl.TEXTURE_2D, textures[unit] ?? null);
        gl.texImage2D(
          gl.TEXTURE_2D,
          0,
          gl.LUMINANCE,
          w,
          h,
          0,
          gl.LUMINANCE,
          gl.UNSIGNED_BYTE,
          data.subarray(start, start + w * h),
        );
      });
      gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    },
    // Frees what this renderer made, and leaves the context alone: a canvas
    // keeps the one context it was first given, so losing it would leave the
    // next renderer on this canvas nothing to draw with.
    dispose() {
      textures.forEach((texture) => gl.deleteTexture(texture));
      gl.deleteBuffer(quad);
      gl.deleteProgram(program);
      gl.deleteShader(vertex);
      gl.deleteShader(fragment);
    },
  };
}

function plain(canvas: HTMLCanvasElement): Renderer {
  const context = canvas.getContext("2d");
  return {
    draw({ width, height, data }) {
      if (context === null) return;
      if (canvas.width !== width || canvas.height !== height) {
        canvas.width = width;
        canvas.height = height;
      }
      const image = context.createImageData(width, height);
      const cw = Math.ceil(width / 2);
      const uAt = width * height;
      const vAt = uAt + cw * Math.ceil(height / 2);
      for (let row = 0; row < height; row++) {
        for (let column = 0; column < width; column++) {
          const chroma = (row >> 1) * cw + (column >> 1);
          const l = 1.164 * ((data[row * width + column] ?? 0) - 16);
          const cb = (data[uAt + chroma] ?? 128) - 128;
          const cr = (data[vAt + chroma] ?? 128) - 128;
          const at = (row * width + column) * 4;
          image.data[at] = l + 1.596 * cr;
          image.data[at + 1] = l - 0.392 * cb - 0.813 * cr;
          image.data[at + 2] = l + 2.017 * cb;
          image.data[at + 3] = 255;
        }
      }
      context.putImageData(image, 0, 0);
    },
    dispose() {},
  };
}
