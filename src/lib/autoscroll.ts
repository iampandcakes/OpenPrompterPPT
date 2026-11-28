// Middle-click scrolling, like a web browser: press the scroll wheel, then
// move the mouse up or down and the page scrolls by itself, faster the
// further the mouse is from where you clicked.
//
// - Click and let go: scrolling stays on until any click, Esc, or the wheel.
// - Hold and move: scrolling stops when you let go.
//
// The window's web view does not do this by itself, so it is done here.

// How far (in pixels) the mouse can move from the start before scrolling begins.
const DEAD_ZONE = 12;
// How fast it scrolls: pixels per second for each pixel past the dead zone.
const SPEED = 7;
const MAX_SPEED = 8000;
// Holding the button longer than this, or moving this far, means "hold and move".
const HOLD_MS = 350;
const HOLD_MOVE = 24;

// Moves something by this many pixels (down is positive).
export type Scroller = (dy: number) => void;

export type AutoscrollOptions = {
  // Chooses what to scroll, given where the middle click landed. Return null
  // to leave the click alone.
  pick: (target: EventTarget | null) => Scroller | null;
  // Called once scrolling starts and once it ends (to pause or re-anchor things).
  onStart?: () => void;
  onEnd?: () => void;
  // Stop when the window loses focus (default true). The notes window never
  // takes focus (so PowerPoint keeps it), so it turns this off.
  stopOnBlur?: boolean;
  // Told what happened and why, for finding problems.
  report?: (message: string) => void;
};

// Finds the nearest element under the click that can scroll up and down.
export function scrollableAncestor(target: EventTarget | null, fallback: HTMLElement | null): Scroller | null {
  let node = target instanceof Element ? target : null;
  while (node && node !== document.documentElement) {
    if (node instanceof HTMLElement) {
      const style = getComputedStyle(node);
      const scrolls = style.overflowY === "auto" || style.overflowY === "scroll";
      if (scrolls && node.scrollHeight > node.clientHeight + 1) return elementScroller(node);
    }
    node = node.parentElement;
  }
  return fallback ? elementScroller(fallback) : null;
}

// Scrolls an element, keeping the fractions of a pixel between frames so
// slow scrolling still moves smoothly.
function elementScroller(element: HTMLElement): Scroller {
  let carry = 0;
  return (dy) => {
    carry += dy;
    const whole = Math.trunc(carry);
    if (whole !== 0) {
      element.scrollTop += whole;
      carry -= whole;
    }
  };
}

// Starts listening for middle clicks. Returns a function that stops it.
export function enableAutoscroll(options: AutoscrollOptions): () => void {
  let scroller: Scroller | null = null;
  let originY = 0;
  let mouseY = 0;
  let pressedAt = 0;
  let farthest = 0;
  let frameId = 0;
  let lastTime = 0;
  let marker: HTMLDivElement | null = null;
  const root = document.documentElement;

  function showMarker(x: number, y: number) {
    marker = document.createElement("div");
    marker.setAttribute("aria-hidden", "true");
    marker.textContent = "▲\n●\n▼";
    Object.assign(marker.style, {
      position: "fixed",
      left: x - 14 + "px",
      top: y - 22 + "px",
      width: "28px",
      height: "44px",
      borderRadius: "14px",
      background: "rgba(40, 40, 44, 0.85)",
      border: "1px solid rgba(255, 255, 255, 0.5)",
      color: "#fff",
      font: "9px/14px sans-serif",
      textAlign: "center",
      whiteSpace: "pre",
      pointerEvents: "none",
      zIndex: "2147483647",
    } as Partial<CSSStyleDeclaration>);
    document.body.appendChild(marker);
  }

  function speedNow(): number {
    const gap = mouseY - originY;
    const past = Math.abs(gap) - DEAD_ZONE;
    if (past <= 0) return 0;
    return Math.sign(gap) * Math.min(MAX_SPEED, past * SPEED);
  }

  function step(time: number) {
    if (!scroller) return;
    const seconds = lastTime === 0 ? 0 : Math.min((time - lastTime) / 1000, 0.1);
    lastTime = time;
    const speed = speedNow();
    root.style.cursor = speed > 0 ? "s-resize" : speed < 0 ? "n-resize" : "ns-resize";
    if (speed !== 0 && seconds > 0) scroller(speed * seconds);
    frameId = requestAnimationFrame(step);
  }

  const report = options.report ?? (() => {});

  function start(event: MouseEvent, chosen: Scroller) {
    report("Middle-click scrolling on");
    scroller = chosen;
    originY = mouseY = event.clientY;
    pressedAt = performance.now();
    farthest = 0;
    lastTime = 0;
    showMarker(event.clientX, event.clientY);
    options.onStart?.();
    frameId = requestAnimationFrame(step);
  }

  function stop(why = "") {
    if (!scroller) return;
    report("Middle-click scrolling off" + (why ? " (" + why + ")" : ""));
    scroller = null;
    cancelAnimationFrame(frameId);
    root.style.cursor = "";
    marker?.remove();
    marker = null;
    options.onEnd?.();
  }

  function onDown(event: MouseEvent) {
    if (scroller) {
      // Any click while scrolling stops it, and does nothing else.
      event.preventDefault();
      event.stopPropagation();
      stop("a click");
      return;
    }
    if (event.button !== 1) return;
    const chosen = options.pick(event.target);
    if (!chosen) {
      report("Middle click here does not scroll");
      return;
    }
    event.preventDefault();
    start(event, chosen);
  }

  function onMove(event: MouseEvent) {
    if (!scroller) return;
    mouseY = event.clientY;
    farthest = Math.max(farthest, Math.abs(mouseY - originY));
  }

  function onUp(event: MouseEvent) {
    if (!scroller || event.button !== 1) return;
    // Held down and moved: that was "hold and move", so let go stops it.
    if (performance.now() - pressedAt > HOLD_MS || farthest > HOLD_MOVE) stop("let go");
  }

  // A middle click can open links in a new window; never do that here.
  function onAuxClick(event: MouseEvent) {
    if (event.button === 1) event.preventDefault();
  }

  function onKey(event: KeyboardEvent) {
    if (scroller && event.key === "Escape") {
      event.preventDefault();
      stop("Esc");
    }
  }

  function onWheel() {
    stop("scroll wheel");
  }

  function onBlur() {
    stop("window lost focus");
  }
  const stopOnBlur = options.stopOnBlur !== false;

  window.addEventListener("mousedown", onDown, true);
  window.addEventListener("mousemove", onMove, true);
  window.addEventListener("mouseup", onUp, true);
  window.addEventListener("auxclick", onAuxClick, true);
  window.addEventListener("keydown", onKey, true);
  window.addEventListener("wheel", onWheel, { capture: true, passive: true });
  if (stopOnBlur) window.addEventListener("blur", onBlur);

  return () => {
    stop();
    window.removeEventListener("mousedown", onDown, true);
    window.removeEventListener("mousemove", onMove, true);
    window.removeEventListener("mouseup", onUp, true);
    window.removeEventListener("auxclick", onAuxClick, true);
    window.removeEventListener("keydown", onKey, true);
    window.removeEventListener("wheel", onWheel, true);
    window.removeEventListener("blur", onBlur);
  };
}
