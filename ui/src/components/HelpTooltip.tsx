import { useEffect, useLayoutEffect, useRef } from "preact/hooks";
import { tf } from "../i18n";
import { tooltipState } from "../state";

export interface HelpTipProps {
  tipKey: string;
  fallback: string;
}

export function HelpTip({ tipKey, fallback }: HelpTipProps) {
  const text = tf(tipKey, fallback);
  const show = (el: HTMLElement): void => {
    tooltipState.value = { text, rect: el.getBoundingClientRect() };
  };
  const hide = (): void => {
    tooltipState.value = null;
  };
  return (
    <button
      type="button"
      class="help-tip"
      aria-label="도움말"
      onPointerEnter={(e) => show(e.currentTarget)}
      onPointerLeave={hide}
      onFocus={(e) => show(e.currentTarget)}
      onBlur={hide}
    >
      ?
    </button>
  );
}

export function HelpTooltip() {
  const tip = tooltipState.value;
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const onScroll = (): void => {
      if (tooltipState.peek()) tooltipState.value = null;
    };
    window.addEventListener("scroll", onScroll, true);
    return () => window.removeEventListener("scroll", onScroll, true);
  }, []);

  useLayoutEffect(() => {
    const el = ref.current;
    if (!tip || !el) return;
    const tipRect = el.getBoundingClientRect();
    const pad = 8;
    let left = tip.rect.left + tip.rect.width / 2 - tipRect.width / 2;
    left = Math.max(pad, Math.min(window.innerWidth - tipRect.width - pad, left));
    let top = tip.rect.bottom + 7;
    if (top + tipRect.height + pad > window.innerHeight) {
      top = Math.max(pad, tip.rect.top - tipRect.height - 7);
    }
    el.style.left = `${left}px`;
    el.style.top = `${top}px`;
  }, [tip]);

  if (!tip) return null;
  return (
    <div ref={ref} class="app-tooltip" id="app-tooltip" role="tooltip">
      {tip.text}
    </div>
  );
}
