export function observe({hold, preAdopt, dropTap, throwPath, journal, historyGap, fakeClock, dropKeys, countScroll, countHold}) {
  const stats = self.startup = {order: [], boundaries: [], requests: [], replies: [], aborts: [], clicks: [], errors: [],
    decodes:0, tasks:0, scheduled:0, identity:crypto.randomUUID(), shown:[]};
  addEventListener('pageshow', event => stats.shown.push(event.persisted));
  addEventListener('pagehide', event => stats.exited = event.persisted);
  const find = id => document.querySelector(`[data-testid="${id}"]`);
  if (countScroll) {
    stats.offsets = 0;
    for (const property of ['scrollLeft', 'scrollTop']) {
      const descriptor = Object.getOwnPropertyDescriptor(Element.prototype, property);
      Object.defineProperty(Element.prototype, property, {...descriptor, get() {
        if (this.dataset?.testid?.startsWith('count-scroll-')) stats.offsets++;
        return descriptor.get.call(this);
      }});
    }
  }
  const nativeTimer = setTimeout.bind(self);
  if (fakeClock) {
    Object.assign(stats, {clockNow:100, wakes:new Set(), peakWakes:0});
    self.exactClock = {
      now: () => stats.clockNow,
      clear: wake => stats.wakes.delete(wake),
      set(run, delay) {
        const wake = {run, delay};
        stats.wakes.add(wake);
        stats.peakWakes = Math.max(stats.peakWakes, stats.wakes.size);
        return wake;
      },
    };
  }
  if (dropKeys) addEventListener('keydown', event => {
    if (event.key === 'ArrowRight') event.stopImmediatePropagation();
  }, true);
  self.beforeActivation = deferred => {
    // Wake the deferred script with a press while the launch reply is held.
    if (deferred && hold && !preAdopt) addEventListener('DOMContentLoaded', () => {
      find('mark').dispatchEvent(new PointerEvent('pointerdown', {bubbles:true}));
    });
    const saved = sessionStorage.getItem('startup-record');
    if (saved) navigation.updateCurrentEntry({state:JSON.parse(saved)});
    if (historyGap) {
      history.replaceState(null, '', '/other');
      history.pushState(null, '', '/');
    }
    if (journal) {
      const stringify = JSON.stringify;
      JSON.stringify = (value, ...args) => {
        if (value?.url === 'https://delivery.example/inventory' && stats.inside === undefined) {
          const mark = find('mark');
          if (mark?.onclick) {
            stats.inside = null;
            mark.dispatchEvent(new MouseEvent('click', {bubbles:true}));
            stats.inside = find('marked').textContent;
          } else if (!stats.journalQueued) {
            stats.journalQueued = true;
            queueMicrotask(() => mark.click());
          }
        }
        return stringify(value, ...args);
      };
    }
    stats.cold = [find('marked')?.textContent, !!find('mark')?.onclick, !!find('row-0')];
    stats.coldPending = find('load-state')?.textContent;
    stats.activationState = [document.visibilityState, document.prerendering];
    stats.activationAt = performance.now();
    nativeTimer(() => stats.order.push(['between', !!find('mark')?.onclick]), 0);
    if (countHold) {
      const work = stats.holdWork = {timers:0, cleared:0, added:0, removed:0};
      const clear = self.clearTimeout;
      self.clearTimeout = id => {
        if (id !== undefined && id === work.timer) {
          work.cleared++;
          work.elapsed = performance.now() - work.started;
        }
        clear(id);
      };
      const add = self.addEventListener;
      self.addEventListener = function (type, listener, options) {
        if (listener.name === 'open' && (type === 'pointerdown' || type === 'keydown')) {
          work.added++;
          options.signal.addEventListener('abort', () => work.removed++, {once:true});
        }
        return add.call(this, type, listener, options);
      };
    }
    self.setTimeout = (run, delay, ...args) => {
      if (countHold && run.name === 'open' && delay > 0) {
        stats.holdWork.timers++;
        stats.holdWork.delay = delay;
        stats.holdWork.started ??= performance.now();
        return stats.holdWork.timer = nativeTimer(run, delay, ...args);
      }
      if (typeof run !== 'function') return nativeTimer(run, delay, ...args);
      if (delay === undefined || delay === 0) stats.scheduled++;
      const invoke = () => {
        if (run.name === 'open') stats.boundaries.push(!!find('mark')?.onclick);
        run(...args);
      };
      const transport = deferred ? 1 : 2;
      if (run.name === 'open' && !delay && (preAdopt && stats.scheduled === 1 || hold && stats.scheduled === transport)) {
        stats.resume = () => nativeTimer(() => {
          stats.tasks++;
          invoke();
        }, 0);
        return;
      }
      return nativeTimer(invoke, delay);
    };
  };
  const parse = JSON.parse;
  JSON.parse = function (source, reviver) {
    const value = parse(source, reviver);
    if (Array.isArray(value?.rows) && value.rows[0]?.label === 'Item 0') stats.decodes++;
    return value;
  };
  addEventListener('click', event => {
    const id = event.target.closest('[data-testid]')?.dataset.testid;
    stats.clicks.push([id, event.isTrusted]);
    if (dropTap && id === 'mark') event.stopImmediatePropagation();
  }, true);
  addEventListener('error', event => stats.errors.push(event.message));
  addEventListener('unhandledrejection', event => stats.errors.push(String(event.reason)));
  const send = fetch;
  self.fetch = (url, options) => {
    if (new URL(url, location.href).hostname !== 'delivery.example') return send(url, options);
    const path = new URL(url).pathname;
    if (journal) stats.markAtDispatch = find('marked').textContent;
    const early = !!document.currentScript?.hasAttribute('data-exact-route-requests');
    stats.requests.push([path, early]);
    stats.order.push(['transport', !!find('mark')?.onclick]);
    options.signal.addEventListener('abort', () => stats.aborts.push(path), {once: true});
    if (path === throwPath) {
      throwPath = undefined;
      new Request('http://[');
    }
    return send('/reply' + path, options).then(response => {
      // The launch task can read a stream or leave it untouched until adoption.
      if (early) response.clone().arrayBuffer().then(() => stats.replies.push(path), () => stats.networkError = path);
      return response;
    }, error => {
      stats.networkError = path;
      throw error;
    });
  };
}
