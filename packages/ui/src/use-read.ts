import { useEffect, useRef, useState } from "react";

/** Whether the end of a box was in view at least once, and not only in the part that one has to scroll to. */
export function useRead() {
  const end = useRef<HTMLElement>(null);
  const [read, setRead] = useState(false);
  /** At least once, it was not. */
  const [long, setLong] = useState(false);
  useEffect(() => {
    const observer = new IntersectionObserver((looks) => {
      if (looks.some((look) => look.isIntersecting)) setRead(true);
      else setLong(true);
    });
    observer.observe(end.current!);
    return () => observer.disconnect();
  }, []);
  return { end, read, long };
}
