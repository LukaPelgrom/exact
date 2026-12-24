// Combined Web entrypoint for `@exact/media` composing the standalone P9 `audio.mjs`
// and `camera.mjs` slices (LLP 1209.003 D1 row 9, LLP 1172.008 E2/E3/E7/E12).
// Single-slice apps import `./audio.mjs` or `./camera.mjs` directly so unused capture
// code is never loaded (P9).

import {
  createAudioMediaSession,
  MAX_CAPTURE_BYTES,
  MAX_RECORDING_DURATION_MS,
} from "./audio.mjs";
import { createCameraMediaSession } from "./camera.mjs";

export const PACKAGE_ID = "@exact/media";
export {
  MAX_RECORDING_DURATION_MS,
  MAX_CAPTURE_BYTES,
  createAudioMediaSession,
  createCameraMediaSession,
};

/**
 * Creates a combined session-scoped `@exact/media` web host adapter delegating to
 * both `audio` and `camera` slices.
 */
export function createMediaSession(context = {}) {
  const audio = createAudioMediaSession(context);
  const camera = createCameraMediaSession(context);
  let destroyed = false;

  return {
    packageId: PACKAGE_ID,
/*levels{*/    audioLevel: audio.audioLevel,/*}else{*//*}levels*/
    async startAudioRecording() {
      return audio.startAudioRecording();
    },

    async stopAudioRecording() {
      return audio.stopAudioRecording();
    },

    async takePhoto(opts) {
      return camera.takePhoto(opts);
    },

    destroy() {
      if (destroyed) return;
      destroyed = true;
      audio.destroy();
      camera.destroy();
    },

    dispose() {
      this.destroy();
    },

    isDestroyed() {
      return destroyed;
    },
  };
}

/** Web host module-loader entrypoint (`host/web-js/modules.js`). */
export function implementation(context = {}) {
  return createMediaSession(context);
}
