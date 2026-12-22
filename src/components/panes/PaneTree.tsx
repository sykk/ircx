import { useRef, useState } from "react";
import { useAppStore } from "@/store";
import { ratioOf, widthDemand, type SplitPath } from "@/store/layout";
import type { Layout } from "@/store/types";
import { ChatPane } from "./ChatPane";

/** How far an arrow key moves a divider, as a share of the split. */
const KEY_STEP = 0.02;

/** How narrow a side-by-side pane may be dragged, in pixels. */
const MIN_PANE_PX = 280;

export function PaneTree() {
  const layout = useAppStore((s) => s.layout);
  if (!layout) return <ChatPane view={null} />;
  return <PaneNode node={layout} path={[]} />;
}

/** `path` is the route from the root to this node: each step says which child was taken. */
function PaneNode({ node, path }: { node: Layout; path: SplitPath }) {
  if (node.type === "view") return <ChatPane view={node.id} />;

  const row = node.direction === "row";
  const ratio = ratioOf(node);
  const [left, right] = node.children;

  return (
    <div className={row ? "flex h-full min-h-0 min-w-0" : "flex h-full min-h-0 min-w-0 flex-col"}>
      {/* Basis zero and a proportional grow, so the two shares divide whatever
          the parent gives this split rather than any fixed width. The explicit
          `minWidth` is what a share alone cannot express: it is set from
          `widthDemand`, so a pane three splits deep carries its floor with it
          rather than trusting the split enforcing it to know it is there. */}
      <div className="min-h-0" style={{ flex: `${ratio} 1 0`, minWidth: MIN_PANE_PX * widthDemand(left) }}>
        <PaneNode node={left} path={[...path, 0]} />
      </div>

      <Divider row={row} path={path} ratio={ratio} left={left} right={right} />

      <div className="min-h-0" style={{ flex: `${1 - ratio} 1 0`, minWidth: MIN_PANE_PX * widthDemand(right) }}>
        <PaneNode node={right} path={[...path, 1]} />
      </div>
    </div>
  );
}

/** The line between two panes, and the handle that moves it. */
function Divider({
  row,
  path,
  ratio,
  left,
  right,
}: {
  row: boolean;
  path: SplitPath;
  ratio: number;
  left: Layout;
  right: Layout;
}) {
  const setSplitRatio = useAppStore((s) => s.setSplitRatio);
  const [dragging, setDragging] = useState(false);
  const self = useRef<HTMLDivElement>(null);

  /** Where the pointer is within the split, as a share of it. */
  const shareAt = (clientX: number, clientY: number): number | null => {
    const split = self.current?.parentElement?.getBoundingClientRect();
    if (!split) return null;
    const span = row ? split.width : split.height;
    if (span === 0) return null;
    return row ? (clientX - split.left) / span : (clientY - split.top) / span;
  };

  /** The same share with neither side below what `widthDemand` says it needs,
   * which the store's share floor cannot express. */
  const held = (share: number): number => {
    if (!row) return share;
    const span = self.current?.parentElement?.getBoundingClientRect().width;
    if (!span) return share;
    const leftPx = MIN_PANE_PX * widthDemand(left);
    const rightPx = MIN_PANE_PX * widthDemand(right);
    if (leftPx + rightPx >= span) return leftPx / (leftPx + rightPx);
    return Math.min(Math.max(share, leftPx / span), 1 - rightPx / span);
  };

  return (
    <div
      ref={self}
      role="separator"
      aria-orientation={row ? "vertical" : "horizontal"}
      aria-label={row ? "Pane width" : "Pane height"}
      aria-valuenow={Math.round(ratio * 100)}
      aria-valuemin={15}
      aria-valuemax={85}
      tabIndex={0}
      className={
        row
          ? "relative w-1 shrink-0 cursor-col-resize hover:bg-[var(--accent-muted)]"
          : "relative h-1 shrink-0 cursor-row-resize hover:bg-[var(--accent-muted)]"
      }
      onPointerDown={(event) => {
        event.currentTarget.setPointerCapture(event.pointerId);
        setDragging(true);
      }}
      onPointerMove={(event) => {
        if (!dragging) return;
        const share = shareAt(event.clientX, event.clientY);
        if (share !== null) setSplitRatio(path, held(share));
      }}
      onPointerUp={(event) => {
        event.currentTarget.releasePointerCapture(event.pointerId);
        setDragging(false);
      }}
      onKeyDown={(event) => {
        const back = row ? "ArrowLeft" : "ArrowUp";
        const on = row ? "ArrowRight" : "ArrowDown";
        if (event.key === back) setSplitRatio(path, held(ratio - KEY_STEP));
        else if (event.key === on) setSplitRatio(path, held(ratio + KEY_STEP));
        else return;
        event.preventDefault();
      }}
    >
      {/* Centred in the target rather than along its leading edge, which is
          where it used to be drawn. The four pixels were there to be caught,
          but they all lay on one side of the line: a pointer aimed at the rule
          and landing a pixel short of it hit a pane instead, and there was
          nothing to say why the divider had not moved. Walked in Chrome at
          1200px — 718 and 719 did nothing, 720 dragged. It is ±2px now,
          around what a person is actually aiming at. */}
      <div
        aria-hidden
        className={
          row
            ? "pointer-events-none absolute inset-y-0 left-1/2 w-px -translate-x-1/2 bg-[var(--border-default)]"
            : "pointer-events-none absolute inset-x-0 top-1/2 h-px -translate-y-1/2 bg-[var(--border-default)]"
        }
      />
    </div>
  );
}
