/* Offline report map controls. All evidence stays text; no network or WebGL required. */
document.querySelectorAll('.report-map').forEach(figure => {
  const svg = figure.querySelector('svg');
  if (!svg) return;
  const initial = svg.viewBox.baseVal;
  const home = { x: initial.x, y: initial.y, w: initial.width, h: initial.height };
  let view = { ...home }, drag = null, moved = false, selectedPoint;
  const update = () => {
    svg.setAttribute('viewBox', `${view.x} ${view.y} ${view.w} ${view.h}`);
    svg.style.setProperty('--map-point-radius', `${4 * view.w / home.w}px`);
    figure.querySelector('[data-map-scale]').textContent = `${(home.w / view.w).toFixed(1)}×`;
  };
  const zoom = (factor, x = .5, y = .5) => {
    const w = Math.max(home.w / 32, Math.min(home.w * 2, view.w * factor));
    const h = w * home.h / home.w;
    view = { x: view.x + (view.w - w) * x, y: view.y + (view.h - h) * y, w, h };
    update();
  };
  const inspect = point => {
    figure.querySelector('[data-map-detail]').textContent = point.querySelector('title')?.textContent || 'Saved point';
    const link = figure.querySelector('[data-map-row]');
    link.href = `#${point.dataset.target}`;
    link.hidden = false;
    selectedPoint?.setAttribute('stroke', '#fff');
    point.setAttribute('stroke', '#111');
    selectedPoint = point;
  };
  figure.querySelector('[data-map-in]').addEventListener('click', () => zoom(.5));
  figure.querySelector('[data-map-out]').addEventListener('click', () => zoom(2));
  figure.querySelector('[data-map-reset]').addEventListener('click', () => { view = { ...home }; update(); });
  figure.querySelector('[data-map-row]').addEventListener('click', event => {
    const target = document.getElementById(event.currentTarget.hash.slice(1));
    if (target) { event.preventDefault(); target.tabIndex = -1; target.focus(); target.scrollIntoView({ block: 'center' }); }
  });
  svg.addEventListener('wheel', event => {
    event.preventDefault();
    const rectangle = svg.getBoundingClientRect();
    zoom(event.deltaY < 0 ? .8 : 1.25, (event.clientX - rectangle.left) / rectangle.width, (event.clientY - rectangle.top) / rectangle.height);
  }, { passive: false });
  svg.addEventListener('pointerdown', event => {
    if (event.button !== 0) return;
    svg.focus(); moved = false;
    drag = { x: event.clientX, y: event.clientY, view: { ...view }, point: event.target.closest('circle[data-target]') };
    svg.setPointerCapture(event.pointerId);
  });
  svg.addEventListener('pointermove', event => {
    if (!drag) return;
    const dx = event.clientX - drag.x, dy = event.clientY - drag.y;
    if (Math.abs(dx) + Math.abs(dy) > 3) moved = true;
    const rectangle = svg.getBoundingClientRect();
    view = { ...view, x: drag.view.x - dx * drag.view.w / rectangle.width, y: drag.view.y - dy * drag.view.h / rectangle.height };
    update();
  });
  svg.addEventListener('pointerup', event => {
    if (drag?.point && !moved) inspect(drag.point);
    drag = null;
    if (svg.hasPointerCapture(event.pointerId)) svg.releasePointerCapture(event.pointerId);
  });
  svg.addEventListener('pointercancel', () => { drag = null; });
  svg.addEventListener('keydown', event => {
    const point = event.target.closest('circle[data-target]');
    if (point && (event.key === 'Enter' || event.key === ' ')) { event.preventDefault(); inspect(point); return; }
    if (['+', '=', '-', 'Home', 'ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown'].includes(event.key)) event.preventDefault();
    if (event.key === '+' || event.key === '=') zoom(.5);
    if (event.key === '-') zoom(2);
    if (event.key === 'Home') view = { ...home };
    if (event.key === 'ArrowLeft') view.x -= view.w / 10;
    if (event.key === 'ArrowRight') view.x += view.w / 10;
    if (event.key === 'ArrowUp') view.y -= view.h / 10;
    if (event.key === 'ArrowDown') view.y += view.h / 10;
    update();
  });
  update();
  let printView;
  window.addEventListener('beforeprint', () => { printView = { ...view }; view = { ...home }; update(); });
  window.addEventListener('afterprint', () => { if (printView) { view = printView; update(); } });
});
