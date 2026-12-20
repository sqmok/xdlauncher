import { nextTick, onBeforeUnmount, onMounted, ref, unref, watch } from 'vue';

// Индикатор в стиле iOS 26 Liquid Glass: не телепортируется между кнопками,
// а переползает к новой, растягиваясь по направлению движения и сжимаясь
// поперёк него, затем пружинно садится точно по размеру кнопки.
// Анимация только transform (translate + scale), без layout и перерисовок
// содержимого, поэтому не конфликтует с фиксом фризов и малой памятью.
export function useLiquidIndicator(containerRef, activeKey) {
  const indicatorRef = ref(null);
  const indicatorStyle = ref({ opacity: 0 });
  let current = null;
  let animation = null;
  let resizeObserver = null;
  let mutationObserver = null;
  let frame = 0;

  const motionOff = () => document.documentElement.dataset.animations === 'off'
    || window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;

  function measure() {
    const container = containerRef.value;
    if (!container) return null;
    const key = String(unref(activeKey) ?? '');
    const button = [...container.querySelectorAll('[data-liquid-key]')]
      .find((el) => el.dataset.liquidKey === key);
    if (!button) return null;
    return { key, x: button.offsetLeft, y: button.offsetTop, w: button.offsetWidth, h: button.offsetHeight };
  }

  function place(animate = false, force = false) {
    const next = measure();
    const el = indicatorRef.value;
    if (!next || !el) {
      animation?.cancel();
      animation = null;
      el?.classList.remove('is-animating');
      indicatorStyle.value = { opacity: 0 };
      current = null;
      return;
    }
    const prev = current;
    const sameTarget = !!prev && prev.key === next.key;
    const sameGeometry = sameTarget && prev.x === next.x && prev.y === next.y && prev.w === next.w && prev.h === next.h;
    // Refresh/resize без смены цели не обрывает уже идущую анимацию:
    // актуальную геометрию применим по её завершении.
    if (!force && sameGeometry) { current = next; return; }
    if (!force && !animate && animation && sameTarget) { current = next; return; }
    current = next;
    indicatorStyle.value = {
      width: `${next.w}px`,
      height: `${next.h}px`,
      transform: `translate3d(${next.x}px, ${next.y}px, 0)`,
      opacity: 1,
    };
    animation?.cancel();
    animation = null;
    el.classList.remove('is-animating');
    if (!animate || !prev || motionOff()) return;

    const dx = next.x - prev.x;
    const dy = next.y - prev.y;
    const distance = Math.hypot(dx, dy);
    if (distance < 1 && Math.abs(next.w - prev.w) < 1 && Math.abs(next.h - prev.h) < 1) return;

    const horizontal = Math.abs(dx) >= Math.abs(dy);
    const stretch = Math.min(distance * 0.42, horizontal ? 110 : 90);
    const avgW = (prev.w + next.w) / 2;
    const avgH = (prev.h + next.h) / 2;
    const midW = avgW + (horizontal ? stretch : -Math.min(8, avgW * 0.14));
    const midH = avgH + (horizontal ? -Math.min(7, avgH * 0.16) : stretch);
    const midX = (prev.x + next.x) / 2 - (midW - avgW) / 2;
    const midY = (prev.y + next.y) / 2 - (midH - avgH) / 2;
    const overW = next.w * (horizontal ? 1.055 : 0.965);
    const overH = next.h * (horizontal ? 0.94 : 1.055);
    const overX = next.x - (overW - next.w) / 2 + dx * 0.035;
    const overY = next.y - (overH - next.h) / 2 + dy * 0.035;
    const rootStyle = getComputedStyle(document.documentElement);
    const liquidFactor = parseFloat(rootStyle.getPropertyValue('--liquid-factor')) || 1;
    const factor = Math.min(2, Math.max(0.1, liquidFactor));
    const duration = Math.min(680, 470 + distance * 0.45) / factor;
    const transform = (x, y, w, h) => `translate3d(${x}px, ${y}px, 0) scale(${w / next.w}, ${h / next.h})`;

    el.classList.add('is-animating');
    animation = el.animate([
      { transform: transform(prev.x, prev.y, prev.w, prev.h), offset: 0 },
      { transform: transform(midX, midY, midW, midH), offset: 0.42 },
      { transform: transform(overX, overY, overW, overH), offset: 0.74 },
      { transform: transform(next.x, next.y, next.w, next.h), offset: 1 },
    ], { duration, easing: 'cubic-bezier(.22, 1.28, .32, 1)', fill: 'both' });
    const running = animation;
    running.finished.then(() => {
      if (animation === running) {
        running.cancel();
        animation = null;
        el.classList.remove('is-animating');
        place(false, true);
      }
    }).catch(() => {});
  }

  function refresh(animate = false) {
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(() => place(animate));
  }

  function observe() {
    resizeObserver?.disconnect();
    mutationObserver?.disconnect();
    const container = containerRef.value;
    if (!container) return;
    resizeObserver = new ResizeObserver(() => refresh(false));
    resizeObserver.observe(container);
    mutationObserver = new MutationObserver(() => refresh(false));
    mutationObserver.observe(container, { childList: true, subtree: true, characterData: true });
    refresh(false);
  }

  const onResize = () => refresh(false);
  watch(() => unref(activeKey), () => refresh(true), { flush: 'post' });
  watch(containerRef, () => nextTick(observe), { flush: 'post' });
  onMounted(() => {
    nextTick(observe);
    document.fonts?.ready?.then(() => refresh(false)).catch(() => {});
    window.addEventListener('resize', onResize);
  });
  onBeforeUnmount(() => {
    cancelAnimationFrame(frame);
    animation?.cancel();
    resizeObserver?.disconnect();
    mutationObserver?.disconnect();
    window.removeEventListener('resize', onResize);
  });

  return { indicatorRef, indicatorStyle, refresh };
}
