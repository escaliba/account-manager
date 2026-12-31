import { useEffect } from "react";
import { inUse } from "./api";

const REPORT_EVERY = 5000;
const KINDS = ["pointerdown", "pointermove", "keydown", "wheel"];

export function useActivity() {
  useEffect(() => {
    let last = -Infinity;
    const note = (event: Event) => {
      // the page also gets moves without movement when something below a resting mouse changes
      const resting =
        event instanceof PointerEvent &&
        event.type === "pointermove" &&
        event.movementX === 0 &&
        event.movementY === 0;
      if (resting || performance.now() - last < REPORT_EVERY) return;
      last = performance.now();
      inUse().catch(() => undefined);
    };
    for (const kind of KINDS) addEventListener(kind, note, { capture: true, passive: true });
    return () => {
      for (const kind of KINDS) removeEventListener(kind, note, { capture: true });
    };
  }, []);
}
