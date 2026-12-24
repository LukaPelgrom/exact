// Pay-for-use HTML media (<video> and <audio>) playback and transition controller.
// Emitted only by publications whose plan contains a Video/Audio node; 0 B otherwise.
const mediaStates = new WeakMap();
const mediaMounted = new Set();
const mediaErrorCodes = [null, 'aborted', 'network', 'decode', 'src-not-supported'];
let mediaHidden = false;
let mediaVisibilityHooked = false;

function mediaErrorCode(el) {
  const code = el?.error?.code;
  return (code && mediaErrorCodes[code]) || 'error';
}

/*picture{*/
function currentPicture() {
  // A detached video leaves its shadow tree while the document still owns the window.
  return r.getRootNode().pictureInPictureElement ?? document.pictureInPictureElement;
}

function pictureError(el, name) {
  const detail = typeof name === 'string' && name ? name : 'UnknownError';
  const event = new CustomEvent('pictureinpictureerror', { detail });
  if (mediaMounted.has(el)) el.dispatchEvent(event);
  else el._pictureError?.(event);
}

// Start during the press. Removal and app commands share the same browser window.
let pendingPicture;
function queuePicture(run) {
  const done = pendingPicture ? pendingPicture.then(run) : run();
  pendingPicture = done;
  done.then(() => {
    if (pendingPicture === done) pendingPicture = null;
  });
  return done;
}

async function exitPicture(el) {
  if (el !== currentPicture()) return;
  if (typeof document.exitPictureInPicture !== 'function') return pictureError(el, 'NotSupportedError');
  try {
    await document.exitPictureInPicture();
  } catch (error) {
    pictureError(el, error?.name);
  }
}

function trackPictureExit(st, done) {
  st.closing = done;
  done.then(() => { if (st.closing === done) st.closing = null; });
  return done;
}

function closePicture(el, st, removing = false) {
  if (!(removing && st.requests)) {
    if (st.closing) return st.closing;
    if (el !== currentPicture()) return;
  }
  return trackPictureExit(st, queuePicture(() => exitPicture(el)));
}

/*}else{*//*}picture*/

/*picture-command{*/
function requestPicture(id, key) {
  focusById(id, key, el => {
    const st = mediaStates.get(el);
    if (!st) return;
    st.requests = (st.requests || 0) + 1;
    queuePicture(async () => {
      try {
        if (el.localName !== 'video' || el.srcObject || !document.pictureInPictureEnabled || typeof el.requestPictureInPicture !== 'function') {
          return pictureError(el, 'NotSupportedError');
        }
        const settled = new Promise(resolve => { st.onPicture = resolve; });
        await el.requestPictureInPicture();
        if (el !== currentPicture()) {
          // Give a queued browser event one task. A canceled presentation may send none.
          globalThis.setTimeout(st.onPicture, 0);
          await settled;
        }
      } catch (error) {
        pictureError(el, error?.name);
      } finally {
        st.onPicture = null;
        st.requests--;
      }
    });
  });
}

function exitCurrentPicture() {
  queuePicture(async () => {
    const el = currentPicture();
    const st = mediaStates.get(el);
    if (st) await trackPictureExit(st, exitPicture(el));
  });
}
/*}else{*//*}picture-command*/

function mediaInactive(el) {
  if (mediaHidden/*picture{*/ && el !== currentPicture()/*}else{*//*}picture*/ || !el.isConnected || el.hidden) return true;
  let cur = el;
  while (cur && cur !== document) {
    if (cur.inert || cur.hidden || cur.getAttribute?.('data-route-top') === 'false') return true;
    cur = cur.parentElement;
  }
  return false;
}

function mediaEmitError(el, code) {
  el._mediaError?.({ target: el, mediaError: code, stopPropagation() {} });
}

// A turn found the value. Its error waits for the end of that turn, which would find it again,
// and lapses when the element has another value by then.
function mediaInvalid(el, name, value) {
  queueMicrotask(() => {
    if (el.isConnected && mediaSame(mediaStates.get(el)?.applied[name], value)) mediaEmitError(el, 'invalid-value');
  });
}

// A value that is not a number equals itself here, and 0 equals -0.
function mediaSame(a, b) {
  return a === b || (a !== a && b !== b);
}

function mediaState(el) {
  let st = mediaStates.get(el);
  if (!st) {
    st = {
      retired: false,
      props: {},
      applied: {},
      paused: undefined,
      seek: undefined,
      threshold: null,
      visibilityBlocked: false,
      observer: null,
      inactivePaused: false,
      onMeta: null,
    };
    st.onMeta = () => {
      if (st.retired || st.seek === undefined) return;
      const target = st.seek;
      st.seek = undefined;
      if (el.currentTime !== target) {
        try { el.currentTime = target; } catch { mediaEmitError(el, 'invalid-value'); }
      }
    };
    el.addEventListener('loadedmetadata', st.onMeta);
    mediaStates.set(el, st);
    mediaMounted.add(el);
    /*picture{*/
    if (el.localName === 'video') {
      const pictureChanged = event => {
        st.onPicture?.();
        if (st.retired && event.type === 'enterpictureinpicture') closePicture(el, st);
        else mediaSyncPlayback(el, st);
      };
      el.addEventListener('enterpictureinpicture', pictureChanged);
      el.addEventListener('leavepictureinpicture', pictureChanged);
    }
    /*}else{*//*}picture*/
    if (!mediaVisibilityHooked && typeof document === 'object') {
      mediaVisibilityHooked = true;
      document.addEventListener('visibilitychange', () => {
        mediaHidden = document.visibilityState === 'hidden';
        mediaSyncAll();
      });
    }
  }
  return st;
}

function mediaSyncPlayback(el, st) {
  if (st.retired) return;
  const props = st.props;
  const inactive = mediaInactive(el);
  if (inactive) {
    /*picture{*/closePicture(el, st);/*}else{*//*}picture*/
    if (!el.paused) {
      el.pause();
      st.inactivePaused = true;
    }
    if (props.paused !== undefined) st.paused = true;
    return;
  }
  if (props.paused === undefined) {
    st.paused = undefined;
    if (st.inactivePaused && el.hasAttribute('autoplay')) {
      st.inactivePaused = false;
      el.play()?.catch(err => {
        if (!st.retired && err?.name === 'NotAllowedError') mediaEmitError(el, 'not-allowed');
      });
    } else {
      st.inactivePaused = false;
    }
    return;
  }
  st.inactivePaused = false;
  const paused = !!props.paused || st.visibilityBlocked/*picture{*/ && el !== currentPicture()/*}else{*//*}picture*/;
  if (paused !== st.paused || props.src !== st.applied.src) {
    st.paused = paused;
    if (paused) {
      el.pause();
    } else {
      el.play()?.catch(err => {
        if (!st.retired && !st.paused && err?.name === 'NotAllowedError') {
          mediaEmitError(el, 'not-allowed');
        }
      });
    }
  }
}

function mediaSyncVisibility(el, st) {
  const props = st.props;
  const raw = props.playbackVisibilityThreshold;
  const num = raw == null ? NaN : Number(raw);
  const threshold = props.paused !== undefined && Number.isFinite(num) && num >= 0 && num <= 1 ? num : null;
  if (st.threshold === threshold) return;
  st.observer?.disconnect();
  st.observer = null;
  st.threshold = threshold;
  st.visibilityBlocked = threshold !== null;
  if (threshold === null || typeof IntersectionObserver !== 'function') return;
  st.observer = new IntersectionObserver(entries => {
    if (st.retired || st.threshold !== threshold || !el.isConnected) return;
    const entry = entries[entries.length - 1];
    st.visibilityBlocked = !entry.isIntersecting || entry.intersectionRatio <= 0 || entry.intersectionRatio < threshold;
    mediaSyncPlayback(el, st);
  }, { threshold: [0, Math.max(Number.EPSILON, threshold)] });
  st.observer.observe(el);
}

function mediaSync(el, props = {}) {
  const st = mediaState(el);
  if (st.retired) return;
  const prev = st.applied;
  st.props = props;
  const srcChanged = props.src !== prev.src;
  if ('muted' in props) {
    const muted = !!props.muted;
    if (el.muted !== muted) el.muted = muted;
  }
  if ('disablepictureinpicture' in props || 'allowsPictureInPicturePlayback' in props) {
    el.disablePictureInPicture = !!props.disablepictureinpicture || props.allowsPictureInPicturePlayback === false;
  }
  if ('volume' in props && !mediaSame(props.volume, prev.volume)) {
    const v = props.volume == null ? 1 : Number(props.volume);
    if (!Number.isFinite(v) || v < 0 || v > 1) mediaInvalid(el, 'volume', props.volume);
    else if (el.volume !== v) { try { el.volume = v; } catch { mediaInvalid(el, 'volume', props.volume); } }
  }
  if ('playbackRate' in props && !mediaSame(props.playbackRate, prev.playbackRate)) {
    const v = props.playbackRate == null ? 1 : Number(props.playbackRate);
    if (!Number.isFinite(v) || v < 0.25 || v > 4) mediaInvalid(el, 'playbackRate', props.playbackRate);
    else if (el.playbackRate !== v) { try { el.playbackRate = v; } catch { mediaInvalid(el, 'playbackRate', props.playbackRate); } }
  }
  if ('preservesPitch' in props && props.preservesPitch !== prev.preservesPitch) {
    const v = props.preservesPitch !== false;
    if ('preservesPitch' in el) el.preservesPitch = v;
  }
  const timeChanged = !mediaSame(props.currentTime, prev.currentTime);
  if ('currentTime' in props && (timeChanged || (srcChanged && props.currentTime != null))) {
    const v = props.currentTime == null ? 0 : Number(props.currentTime);
    if (!Number.isFinite(v) || v < 0) { if (timeChanged) mediaInvalid(el, 'currentTime', props.currentTime); }
    else if (!el.readyState) st.seek = v;
    else if (el.currentTime !== v) { try { el.currentTime = v; } catch { mediaInvalid(el, 'currentTime', props.currentTime); } }
  }
  mediaSyncVisibility(el, st);
  mediaSyncPlayback(el, st);
  st.applied = { ...props };
}

function mediaSyncAll() {
  for (const el of [...mediaMounted]) {
    if (!el.isConnected) {
      mediaUnmount(el);
      continue;
    }
    const st = mediaStates.get(el);
    if (st && !st.retired) mediaSyncPlayback(el, st);
  }
}

function mediaUnmount(node) {
  const st = mediaStates.get(node);
  if (st) {
    st.retired = true;
    st.observer?.disconnect();
    st.observer = null;
    if (st.onMeta) node.removeEventListener('loadedmetadata', st.onMeta);
    /*picture{*/
    const closing = closePicture(node, st, true);
    if (closing) {
      node.pause();
      closing.then(release);
    } else release();
    function release() {
    /*}else{*//*}picture*/
      // Pausing alone leaves the last frame and buffered ranges available on the detached element.
      node.removeAttribute('src');
      node.load();
      mediaStates.delete(node);
    /*picture{*/}/*}else{*//*}picture*/
    mediaMounted.delete(node);
  }
  if (node.children) for (const child of node.children) mediaUnmount(child);
}

function mediaDestroyAll() {
  for (const el of [...mediaMounted]) mediaUnmount(el);
}
