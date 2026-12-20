function attachRefresh(node, run) {
  let start;
  const busy = () => node.dataset.exactRefreshing === 'true';
  function reset() {
    start = undefined;
    node.dataset.exactPull = '';
  }
  reset();
  node.addEventListener('touchstart', event => {
    reset();
    if (busy() || node.scrollTop > 0 || event.touches.length !== 1) return;
    for (let el = event.target; el && el !== node; el = el.parentElement) {
      if (el.hasAttribute('data-exact-pull') ||
          (el.scrollHeight > el.clientHeight && /auto|scroll/.test(getComputedStyle(el).overflowY))) return;
    }
    start = event.touches[0];
  }, {passive:true});
  node.addEventListener('touchmove', event => {
    if (!start) return;
    const touch = event.touches[0];
    if (busy() || node.scrollTop > 0 || event.touches.length !== 1 ||
        touch.identifier !== start.identifier || !event.cancelable) return reset();
    const dy = touch.clientY - start.clientY;
    if (dy < 0 || Math.abs(touch.clientX - start.clientX) > dy) return reset();
    event.preventDefault();
    node.dataset.exactPull = dy >= 64 ? 'ready' : '';
  }, {passive:false});
  node.addEventListener('touchcancel', reset, {passive:true});
  node.addEventListener('touchend', event => {
    if (!start) return;
    const ready = node.dataset.exactPull === 'ready' && !busy() &&
      node.scrollTop <= 0 && !event.touches.length && event.changedTouches[0]?.identifier === start.identifier;
    reset();
    if (ready) run(event);
  });
}
