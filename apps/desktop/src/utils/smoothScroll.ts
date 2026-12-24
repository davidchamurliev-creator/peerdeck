const activeVerticalRaf = new WeakMap<HTMLElement, number>();
const activeHorizontalRaf = new WeakMap<HTMLElement, number>();

function prefersReducedMotion(): boolean {
  if (typeof window === "undefined" || !window.matchMedia) {
    return false;
  }
  return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

function easeOutQuint(t: number): number {
  const inv = 1 - t;
  return 1 - inv * inv * inv * inv * inv;
}

export function cancelSmoothScroll(container: HTMLElement | null): void {
  if (!container) {
    return;
  }
  const rafId = activeVerticalRaf.get(container);
  if (rafId !== undefined) {
    window.cancelAnimationFrame(rafId);
    activeVerticalRaf.delete(container);
    container.style.scrollBehavior = "";
  }
}

export function smoothScrollContainerTo(
  container: HTMLElement | null,
  targetTop: number,
  durationMs = 420
): void {
  if (!container) {
    return;
  }
  cancelSmoothScroll(container);

  const maxScroll = Math.max(0, container.scrollHeight - container.clientHeight);
  const clampedTarget = Math.min(maxScroll, Math.max(0, Math.round(targetTop)));
  const startTop = container.scrollTop;
  const delta = clampedTarget - startTop;

  if (Math.abs(delta) < 1 || durationMs <= 0 || prefersReducedMotion()) {
    container.style.scrollBehavior = "auto";
    container.scrollTop = clampedTarget;
    container.style.scrollBehavior = "";
    return;
  }

  container.style.scrollBehavior = "auto";
  const startTime = performance.now();

  const step = (now: number) => {
    const elapsed = now - startTime;
    const progress = Math.min(1, Math.max(0, elapsed / durationMs));
    const eased = easeOutQuint(progress);
    container.scrollTop = startTop + delta * eased;

    if (progress < 1) {
      const nextId = window.requestAnimationFrame(step);
      activeVerticalRaf.set(container, nextId);
    } else {
      container.scrollTop = clampedTarget;
      activeVerticalRaf.delete(container);
      container.style.scrollBehavior = "";
    }
  };

  const firstId = window.requestAnimationFrame(step);
  activeVerticalRaf.set(container, firstId);
}

export function cancelSmoothHorizontalScroll(container: HTMLElement | null): void {
  if (!container) {
    return;
  }
  const prevId = activeHorizontalRaf.get(container);
  if (prevId !== undefined) {
    window.cancelAnimationFrame(prevId);
    activeHorizontalRaf.delete(container);
    container.style.scrollBehavior = "";
  }
}

export function smoothScrollHorizontalTo(
  container: HTMLElement | null,
  targetLeft: number,
  durationMs = 300
): void {
  if (!container) {
    return;
  }
  cancelSmoothHorizontalScroll(container);

  const maxScroll = Math.max(0, container.scrollWidth - container.clientWidth);
  const clampedTarget = Math.min(maxScroll, Math.max(0, Math.round(targetLeft)));
  const startLeft = container.scrollLeft;
  const delta = clampedTarget - startLeft;

  if (Math.abs(delta) < 1 || durationMs <= 0 || prefersReducedMotion()) {
    container.style.scrollBehavior = "auto";
    container.scrollLeft = clampedTarget;
    container.style.scrollBehavior = "";
    return;
  }

  container.style.scrollBehavior = "auto";
  const startTime = performance.now();

  const step = (now: number) => {
    const elapsed = now - startTime;
    const progress = Math.min(1, Math.max(0, elapsed / durationMs));
    const eased = easeOutQuint(progress);
    container.scrollLeft = startLeft + delta * eased;

    if (progress < 1) {
      const nextId = window.requestAnimationFrame(step);
      activeHorizontalRaf.set(container, nextId);
    } else {
      container.scrollLeft = clampedTarget;
      activeHorizontalRaf.delete(container);
      container.style.scrollBehavior = "";
    }
  };

  const firstId = window.requestAnimationFrame(step);
  activeHorizontalRaf.set(container, firstId);
}
