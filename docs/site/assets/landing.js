function revealHeadline() {
  const landing = document.getElementById('landing');
  const copy = document.getElementById('landing-copy');
  const reduced = matchMedia('(prefers-reduced-motion: reduce)');
  const listeners = new AbortController();
  const options = { signal: listeners.signal };
  const lineStagger = 200;
  const fallback = copy.getAnimations().find(animation => animation.animationName === 'landing-copy-reveal');
  const controls = landing.getAnimations({ subtree: true }).filter(animation => animation.animationName === 'landing-control-reveal');
  let settled = false, observer;
  let replacements = [], words = [];
  const unwrap = () => {
    for (const [original, nodes] of replacements) {
      nodes[0].replaceWith(original);
      for (const node of nodes.slice(1)) node.remove();
    }
    replacements = [];
    for (const animation of words) animation.cancel();
    words = [];
  };
  const finish = () => {
    if (settled) return;
    settled = true;
    for (const animation of [fallback, ...controls, ...words]) {
      if (animation && animation.playState !== 'idle') animation.finish();
    }
    landing.classList.add('landing-entered');
    unwrap();
    observer?.disconnect();
    listeners.abort();
  };
  // Restore the original text before the browser anchors a selection in a temporary span.
  copy.addEventListener('pointerdown', finish, options);
  landing.addEventListener('focusin', finish, options);
  addEventListener('pagehide', finish, options);
  reduced.addEventListener('change', () => { if (reduced.matches) finish(); }, options);
  if (reduced.matches || landing.matches(':focus-within') || !controls.length) return finish();
  Promise.all(controls.map(animation => animation.finished)).then(finish, finish);
  if (!fallback) return;
  document.fonts.ready.then(() => {
    const timing = fallback.effect.getTiming();
    if (settled || fallback.playState === 'idle' || fallback.currentTime >= timing.delay) return;
    const before = copy.getBoundingClientRect();
    const walker = document.createTreeWalker(copy, NodeFilter.SHOW_TEXT);
    const originals = [];
    while (walker.nextNode()) originals.push(walker.currentNode);
    const spans = [];
    for (const original of originals) {
      const nodes = original.textContent.split(/(\s+)/).filter(Boolean).map(text => {
        if (/^\s+$/.test(text)) return document.createTextNode(text);
        const span = document.createElement('span');
        span.className = 'landing-copy-word';
        span.textContent = text;
        spans.push(span);
        return span;
      });
      if (!nodes.length) continue;
      original.replaceWith(...nodes);
      replacements.push([original, nodes]);
    }
    const after = copy.getBoundingClientRect();
    if (Math.abs(before.height - after.height) > 0.5 || Math.abs(before.width - after.width) > 0.5) {
      unwrap();
      return;
    }
    const rows = [];
    const boxes = spans.map(span => span.getBoundingClientRect());
    const lines = boxes.map(box => {
      let line = rows.findIndex(row => Math.abs(row.top - box.top) < 1);
      if (line < 0) {
        line = rows.length;
        rows.push({ top: box.top, left: box.left, right: box.right });
      } else {
        rows[line].left = Math.min(rows[line].left, box.left);
        rows[line].right = Math.max(rows[line].right, box.right);
      }
      return line;
    });
    const start = document.timeline.currentTime;
    const keyframes = fallback.effect.getKeyframes();
    fallback.cancel();
    words = spans.map((span, index) => {
      const row = rows[lines[index]];
      const width = row.right - row.left, offset = boxes[index].left - row.left;
      // Each word sees the same moving gradient in its line’s coordinates.
      const frames = keyframes.map(frame => ({
        ...frame,
        maskSize: `${2.5 * width}px 100%`,
        maskPosition: `${-offset - width * (1.5 - 1.25 * frame.computedOffset)}px 0px`,
      }));
      const animation = span.animate(frames, { duration: timing.duration, delay: lines[index] * lineStagger, fill: 'backwards' });
      animation.startTime = start;
      return animation;
    });
    const controlStart = controls[0].effect.getTiming().delay;
    const headlineEnd = Number(timing.duration) + (rows.length - 1) * lineStagger;
    for (const animation of controls) {
      animation.effect.updateTiming({ delay: headlineEnd - 120 + animation.effect.getTiming().delay - controlStart });
      animation.startTime = start;
    }
    Promise.all(words.map(animation => animation.finished)).then(unwrap, finish);
    observer = new ResizeObserver(() => {
      if (Math.abs(copy.getBoundingClientRect().width - before.width) > 0.5) finish();
    });
    observer.observe(copy);
  }).catch(finish);
}

async function loadStars() {
  const landingStars = document.getElementById('landing-stars');
  const cacheKey = 'dev.exact.docs:github-stars';
  const validCount = count => Number.isSafeInteger(count) && count >= 0;
  const showCount = count => {
    const formatted = count.toLocaleString('en-US');
    document.getElementById('landing-star-count').textContent = formatted;
    landingStars.setAttribute('aria-label', `${formatted} GitHub stars for expo/exact`);
  };
  try {
    const cached = JSON.parse(localStorage.getItem(cacheKey));
    const age = Date.now() - cached?.at;
    if (validCount(cached?.count) && Number.isFinite(cached?.at) && age >= 0 && age < 3600000) {
      showCount(cached.count);
      return;
    }
  } catch {}
  landingStars.setAttribute('aria-busy', 'true');
  try {
    const response = await fetch('https://api.github.com/repos/expo/exact', { signal: AbortSignal.timeout(5000) });
    if (!response.ok) return;
    const { stargazers_count: count } = await response.json();
    if (!validCount(count)) return;
    showCount(count);
    try { localStorage.setItem(cacheKey, JSON.stringify({ count, at: Date.now() })); } catch {}
  } catch {
    // The link remains available when the count cannot be loaded.
  } finally {
    landingStars.setAttribute('aria-busy', 'false');
  }
}

loadStars();
revealHeadline();

const controls = document.querySelector('.metrics');
controls.addEventListener('change', ({ target }) => {
  document.getElementById('statistic').textContent = target.labels[0].textContent.trim() + ' LCP';
  for (const row of document.querySelectorAll('#results tr')) {
    const time = row.dataset[target.value];
    row.querySelector('.bar').style.setProperty('--time', time);
    row.lastElementChild.textContent = time + ' ms';
  }
});
controls.hidden = false;
