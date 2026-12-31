import { useState } from "react";

const DOUBLE_CLICK = 250;

export function useSure() {
  const [askedAt, setAskedAt] = useState<number | null>(null);
  return {
    sure: askedAt !== null,
    ask: () => setAskedAt(performance.now()),
    forget: () => setAskedAt(null),
    confirm: (act: () => void) => {
      if (askedAt !== null && performance.now() - askedAt >= DOUBLE_CLICK) act();
    },
  };
}
