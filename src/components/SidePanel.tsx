import { useRef, useState, type KeyboardEvent, type PointerEvent, type ReactNode } from "react";

const KEY = "jackson.sidePanelWidth";
const MIN_PANEL = 340;
const MIN_CHAT = 340;

function stored(): number | null {
  const n = Number(localStorage.getItem(KEY));
  return n >= MIN_PANEL ? n : null;
}

/** Right-hand panel with a draggable left edge. The width is shared by all panels and remembered. */
export function SidePanel({ children }: { children: ReactNode }) {
  const ref = useRef<HTMLElement>(null);
  const [width, setWidth] = useState<number | null>(stored);
  const [dragging, setDragging] = useState(false);

  const resize = (px: number) => {
    const room = (ref.current?.parentElement?.clientWidth ?? Infinity) - MIN_CHAT;
    const w = Math.round(Math.max(MIN_PANEL, Math.min(px, room)));
    setWidth(w);
    localStorage.setItem(KEY, String(w));
  };
  const reset = () => {
    setWidth(null);
    localStorage.removeItem(KEY);
  };

  const onPointerMove = (e: PointerEvent) => {
    if (dragging && ref.current) resize(ref.current.getBoundingClientRect().right - e.clientX);
  };
  const onKeyDown = (e: KeyboardEvent) => {
    const step = e.key === "ArrowLeft" ? 32 : e.key === "ArrowRight" ? -32 : 0;
    if (!step || !ref.current) return;
    e.preventDefault();
    resize(ref.current.offsetWidth + step);
  };

  return (
    <aside
      ref={ref}
      style={{ width: width ?? "min(48%, 740px)", minWidth: MIN_PANEL, maxWidth: `max(${MIN_PANEL}px, calc(100% - ${MIN_CHAT}px))` }}
      className="relative h-full shrink-0 border-l border-line bg-bg"
    >
      <div
        role="separator"
        aria-orientation="vertical"
        aria-label="Resize panel"
        tabIndex={0}
        title="Drag to resize, double-click to reset"
        onPointerDown={(e) => {
          if (e.button !== 0) return;
          e.preventDefault();
          e.currentTarget.setPointerCapture(e.pointerId);
          setDragging(true);
        }}
        onPointerMove={onPointerMove}
        onPointerUp={() => setDragging(false)}
        onLostPointerCapture={() => setDragging(false)}
        onDoubleClick={reset}
        onKeyDown={onKeyDown}
        className={`absolute inset-y-0 -left-1 z-20 w-2 cursor-col-resize touch-none outline-none transition-colors hover:bg-accent/40 focus-visible:bg-accent/40 ${dragging ? "bg-accent/40" : ""}`}
      />
      {/* A preview iframe would swallow the pointer mid-drag. */}
      <div className={`flex h-full flex-col ${dragging ? "pointer-events-none select-none" : ""}`}>{children}</div>
    </aside>
  );
}
