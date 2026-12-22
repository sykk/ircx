import { defineConfig, type Plugin } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const ROOT = fileURLToPath(new URL(".", import.meta.url));

/** The port comes from `devUrl`, which is the address Tauri bakes into the binary. */
function devPort(): number {
  const conf = JSON.parse(readFileSync(new URL("./src-tauri/tauri.conf.json", import.meta.url), "utf8"));
  const port = Number(new URL(conf.build.devUrl).port);
  if (!Number.isInteger(port) || port <= 0) {
    throw new Error(`src-tauri/tauri.conf.json devUrl has no usable port: ${conf.build.devUrl}`);
  }
  return port;
}

/** Names the checkout this server is serving, on every response. */
function namesItsRoot(): Plugin {
  return {
    name: "ircx-names-its-root",
    configureServer(server) {
      server.middlewares.use((_request, response, next) => {
        response.setHeader("x-ircx-root", ROOT);
        next();
      });
    },
  };
}

export default defineConfig({
  plugins: [react(), tailwindcss(), namesItsRoot()],
  clearScreen: false,
  resolve: {
    alias: { "@": fileURLToPath(new URL("./src", import.meta.url)) },
  },
  server: {
    port: devPort(),
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**", "**/target/**"] },
  },
  build: { target: "esnext", sourcemap: true },
});
