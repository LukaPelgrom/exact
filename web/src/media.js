// Pay-for-use HTML media (<video> and <audio>) playback and transition controller.
// Emitted only by publications whose plan contains a Video/Audio node; 0 B otherwise.
const mediaStates = new Map();
const mediaErrorCodes = [null, 'aborted', 'network', 'decode', 'src-not-supported'];
// What an element does before its first command. A person can have changed it since.
const mediaInitial = { volume: 1, playbackRate: 1, currentTime: 0 };
let mediaHidden = false, mediaVisibilityHooked = false;

function mediaErrorCode(el) {
  return mediaErrorCodes[el?.error?.code] || 'error';
}

/*picture{*/
function currentPicture() {
  // A detached video leaves its shadow tree while the document still owns the window.
  return r.getRootNode().pictureInPictureElement ?? document.pictureInPictureElement;
}

function pictureError(el, name) {
  const detail = typeof name === 'string' && name ? name : 'UnknownError';
  const event = new CustomEvent('pictureinpictureerror', { detail });
  const st = mediaStates.get(el);
  if (st && !st.retired) el.dispatchEvent(event);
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
  return mediaHidden/*picture{*/ && el !== currentPicture()/*}else{*//*}picture*/ || !el.isConnected || !!el.closest('[inert],[hidden],[data-route-top="false"]');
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

function mediaSet(el, name, value) {
  if (el[name] !== value) try { el[name] = value; } catch { mediaInvalid(el, name, mediaStates.get(el).props[name]); }
}

function mediaState(el) {
  let st = mediaStates.get(el);
  if (!st) {
    st = { props: {}, applied: mediaInitial, threshold: null, visibilityBlocked: false };
    st.onMeta = () => {
      if (st.retired || st.seek === undefined) return;
      const target = st.seek;
      st.seek = undefined;
      mediaSet(el, 'currentTime', target);
    };
    el.addEventListener('loadedmetadata', st.onMeta);
    mediaStates.set(el, st);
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

function mediaPlay(el, st) {
  el.play()?.catch(err => {
    if (!st.retired && !st.paused && err?.name === 'NotAllowedError') mediaEmitError(el, 'not-allowed');
  });
}

function mediaSyncPlayback(el, st) {
  if (st.retired) return;
  const props = st.props;
  /*media.auto{*/
  // The page's own `paused` undoes a start by `autoplay`. No action hears of it, nor of the stop.
  if (props.paused && st.applied === mediaInitial && !el._load?.plays) {
    if (!el.paused) {
      const undone = new AbortController();
      for (const type of ['play', 'playing', 'pause', 'emptied']) el.addEventListener(type, e => {
        e.stopImmediatePropagation();
        if (type === 'pause' || type === 'emptied') undone.abort();
      }, { capture: true, signal: undone.signal });
    }
    el._early = undefined;
    if (el._load) el._load.stop = 0;
    el.pause();
  }
  /*}else{*//*}media.auto*/
  if (mediaInactive(el)) {
    /*media.early{*/
    // A press in the log can show again what an earlier one hid. What all of them leave counts,
    // so the last command no longer tells what the element does.
    if (!el.paused) {
      st.paused = undefined;
      return queueMicrotask(() => {
        /*picture{*/if (mediaInactive(el)) closePicture(el, st);/*}else{*//*}picture*/
        if (el.paused || !mediaInactive(el)) return;
        el.pause();
        st.inactivePaused = true;
        if (st.props.paused !== undefined) st.paused = true;
      });
    }
    /*picture{*/closePicture(el, st);/*}else{*//*}picture*/
    /*}else{*/
    /*picture{*/closePicture(el, st);/*}else{*//*}picture*/
    if (!el.paused) {
      el.pause();
      st.inactivePaused = true;
    }
    /*}media.early*/
    if (props.paused !== undefined) st.paused = true;
    return;
  }
  const resume = st.inactivePaused && el.hasAttribute('autoplay');
  st.inactivePaused = false;
  if (props.paused === undefined) {
    st.paused = undefined;
    if (resume) mediaPlay(el, st);
    return;
  }
  const paused = !!props.paused || st.visibilityBlocked/*picture{*/ && el !== currentPicture()/*}else{*//*}picture*/;
  if (paused !== st.paused || props.src !== st.applied.src) {
    st.paused = paused;
    /*media.early{*/
    const load = el._load;
    // A start from before a stop of the page reaches no action. `stop` counts the later choices.
    if (paused && load) load.stop = load.plays | 0;
    // An early event of this source tells what the element already does. A choice that a person
    // made after this command stays.
    if (load?.plays || paused === el._early) return;
    // A later press in the log can ask for the opposite. What the last one leaves counts.
    queueMicrotask(() => {
      if (st.retired || st.paused !== paused) return;
      if (paused) el.pause();
      else mediaPlay(el, st);
    });
    /*}else{*/
    if (paused) el.pause();
    else mediaPlay(el, st);
    /*}media.early*/
  }
}

function mediaSyncVisibility(el, st) {
  const props = st.props;
  const num = Number(props.playbackVisibilityThreshold ?? NaN);
  const threshold = props.paused !== undefined && Number.isFinite(num) && num >= 0 && num <= 1 ? num : null;
  if (st.threshold === threshold) return;
  st.observer?.disconnect();
  st.observer = null;
  st.threshold = threshold;
  st.visibilityBlocked = threshold !== null;
  /*media.early{*/
  // What already plays goes on until the first report.
  if (el._early !== undefined) st.visibilityBlocked = false;
  /*}else{*//*}media.early*/
  if (threshold === null || typeof IntersectionObserver !== 'function') return;
  st.observer = new IntersectionObserver(entries => {
    if (st.retired || st.threshold !== threshold || !el.isConnected) return;
    const entry = entries[entries.length - 1];
    st.visibilityBlocked = !entry.isIntersecting || entry.intersectionRatio <= 0 || entry.intersectionRatio < threshold;
    /*media.early{*/
    // A play that the script let stand ends out of view.
    if (st.visibilityBlocked && !el.paused) st.paused = undefined;
    /*}else{*//*}media.early*/
    mediaSyncPlayback(el, st);
  }, { threshold: [0, Math.max(Number.EPSILON, threshold)] });
  st.observer.observe(el);
}

function mediaSync(el, props = {}) {
  const st = mediaState(el);
  if (st.retired) return;
  const prev = st.applied;
  st.props = props;
  let srcChanged = 'src' in prev && props.src !== prev.src;
  /*media.loads{*/
  // The first command can be for a source that the page had stored, not for the published one.
  if (prev === mediaInitial) srcChanged = 'src' in props && props.src != (el._load?.src ?? el.getAttribute('src'));
  if (srcChanged) {
    el._load = {};
    el._early = undefined;
  }
  /*}else{*//*}media.loads*/
  const changed = name => name in props && !mediaSame(prev === mediaInitial ? props[name] ?? prev[name] : props[name], prev[name]);
  if ('muted' in props) mediaSet(el, 'muted', !!props.muted);
  if ('disablepictureinpicture' in props || 'allowsPictureInPicturePlayback' in props) {
    el.disablePictureInPicture = !!props.disablepictureinpicture || props.allowsPictureInPicturePlayback === false;
  }
  for (const [name, least, most] of [['volume', 0, 1], ['playbackRate', 0.25, 4]]) {
    if (!changed(name)) continue;
    const v = Number(props[name] ?? 1);
    if (v >= least && v <= most) mediaSet(el, name, v);
    else mediaInvalid(el, name, props[name]);
  }
  if ('preservesPitch' in props && 'preservesPitch' in el) mediaSet(el, 'preservesPitch', props.preservesPitch !== false);
  /*media.times{*/
  // The browser moves the playhead before it queues seeking. Protect that choice
  // through replay, without blocking a later command from the live page.
  if (prev === mediaInitial && !srcChanged && el.seeking && !el._load?.moves) {
    const load = el._load ??= {};
    load.moves = 1;
    el.addEventListener('seeking', () => load.moves = 0, { once: true });
  }
  /*}else{*//*}media.times*/
  const timeChanged = changed('currentTime');
  if (timeChanged || srcChanged && props.currentTime != null) {
    const v = props.currentTime == null ? 0 : Number(props.currentTime);
    if (!Number.isFinite(v) || v < 0) { if (timeChanged) mediaInvalid(el, 'currentTime', props.currentTime); }
    // A replayed update can describe an old position. Only a new source or a later command
    // should move a player again.
    else /*media.times{*/if (srcChanged || !el._load?.moves && props.currentTime !== el._early) /*}else{*//*}media.times*/{
      if (!el.readyState) st.seek = v;
      else mediaSet(el, 'currentTime', v);
    }
  }
  /*media.early{*/
  // A start whose event is still on its way counts like one in the log. Where `autoplay` can
  // start the element, the pointer or the focus on it tells that a person did.
  const begun = prev === mediaInitial && !srcChanged && !el.paused && el._early === undefined/*media.auto{*/ && (!el.autoplay || /*media.user-start*/)/*}else{*//*}media.auto*/;
  if (begun) (el._load ??= {}).plays = 1;
  /*}else{*//*}media.early*/
  mediaSyncVisibility(el, st);
  mediaSyncPlayback(el, st);
  /*media.early{*/
  if (begun) el._load.plays = 0;
  /*}else{*//*}media.early*/
  st.applied = { ...props };
}

function mediaSyncAll() {
  for (const [el, st] of [...mediaStates]) el.isConnected ? mediaSyncPlayback(el, st) : mediaUnmount(el);
}

function mediaUnmount(node) {
  const st = mediaStates.get(node);
  // A closing picture keeps its entry until the browser returns the window.
  if (st/*picture{*/ && !st.retired/*}else{*//*}picture*/) {
    st.retired = true;
    st.observer?.disconnect();
    node.removeEventListener('loadedmetadata', st.onMeta);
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
  }
  if (node.children) for (const child of node.children) mediaUnmount(child);
}

function mediaDestroyAll() {
  for (const el of [...mediaStates.keys()]) mediaUnmount(el);
}
