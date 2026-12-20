// Session-scoped Web adapter for `@exact/media` (`camera` P9 slice)
// (LLP 1209.003 D1 row 9, LLP 1172.008 E2/E3/E7/E12, LLP 1172.008.000 §3.5).
// Standalone camera slice linking ZERO audio/MediaRecorder code (P9). Captures real photo
// bytes via `ImageCapture.takePhoto()` or `<canvas>.toBlob()`, returns a real `blob:` object
// URL tracked for `URL.revokeObjectURL` cleanup in `destroy()`, and always stops camera tracks.
// The capture stream is held in session state so `destroy()` stops its tracks at once, even
// while `takePhoto()` is still awaiting the frame.

export const PACKAGE_ID = "@exact/media";
export const SLICE_NAME = "camera";

function makeError(code, message) {
  const err = new Error(message);
  err.code = code;
  return err;
}

function stopStreamTracks(stream) {
  if (!stream || typeof stream.getTracks !== "function") return;
  for (const track of stream.getTracks()) {
    if (track && typeof track.stop === "function") {
      track.stop();
    }
  }
}

async function captureFrameBlob(stream, { ImageCaptureCtor, doc }) {
  const videoTracks =
    typeof stream.getVideoTracks === "function"
      ? stream.getVideoTracks()
      : typeof stream.getTracks === "function"
        ? stream.getTracks().filter((t) => t?.kind === "video")
        : [];
  const track = videoTracks[0] ?? null;

  if (track && typeof ImageCaptureCtor === "function") {
    const capture = new ImageCaptureCtor(track);
    if (typeof capture.takePhoto === "function") {
      const blob = await capture.takePhoto();
      if (blob && Number(blob.size) > 0) {
        return blob;
      }
      throw makeError("CameraUnavailable", "ImageCapture.takePhoto returned empty image data");
    }
  }

  if (doc && typeof doc.createElement === "function") {
    const video = doc.createElement("video");
    video.srcObject = stream;
    if (typeof video.play === "function") {
      await video.play();
    }
    const width = Number(video.videoWidth || 640);
    const height = Number(video.videoHeight || 480);
    const canvas = doc.createElement("canvas");
    canvas.width = width;
    canvas.height = height;
    const ctx = typeof canvas.getContext === "function" ? canvas.getContext("2d") : null;
    if (!ctx || typeof ctx.drawImage !== "function" || typeof canvas.toBlob !== "function") {
      throw makeError("CameraUnavailable", "2D canvas frame capture is unavailable");
    }
    ctx.drawImage(video, 0, 0, width, height);
    const blob = await new Promise((resolve) => {
      canvas.toBlob((b) => resolve(b), "image/jpeg", 0.92);
    });
    if (blob && Number(blob.size) > 0) {
      return blob;
    }
    throw makeError("CameraUnavailable", "canvas.toBlob returned empty image data");
  }

  throw makeError(
    "CameraUnavailable",
    "neither ImageCapture.takePhoto nor canvas.toBlob is available to capture a real photo frame"
  );
}

/**
 * Creates a session-scoped `@exact/media` camera-only web host adapter.
 */
export function createCameraMediaSession(context = {}) {
  const mediaDevices =
    context?.navigator?.mediaDevices ??
    context?.mediaDevices ??
    globalThis.navigator?.mediaDevices ??
    null;
  const ImageCaptureCtor = context?.ImageCapture ?? globalThis.ImageCapture ?? null;
  const doc = context?.document ?? globalThis.document ?? null;
  const URLObj = context?.URL ?? globalThis.URL ?? null;

  let destroyed = false;
  let capturing = false;
  let activeCaptureStream = null;
  const createdObjectUrls = new Set();

  function ensureAlive() {
    if (destroyed) {
      throw makeError("SESSION_DESTROYED", `${PACKAGE_ID} camera session is destroyed`);
    }
  }

  return {
    packageId: PACKAGE_ID,
    sliceName: SLICE_NAME,

    async takePhoto({ foreground = true } = {}) {
      ensureAlive();
      if (!foreground) {
        throw makeError("FOREGROUND_REQUIRED", "takePhoto requires foreground session state");
      }
      if (capturing) {
        throw makeError("Busy", "camera capture already in progress");
      }
      if (!mediaDevices || typeof mediaDevices.getUserMedia !== "function") {
        throw makeError("CameraUnavailable", "navigator.mediaDevices.getUserMedia is unavailable");
      }
      if (!URLObj || typeof URLObj.createObjectURL !== "function") {
        throw makeError("CameraUnavailable", "URL.createObjectURL is unavailable");
      }

      capturing = true;
      let stream = null;
      try {
        stream = await mediaDevices.getUserMedia({ audio: false, video: true });
        ensureAlive();
        activeCaptureStream = stream;
        const blob = await captureFrameBlob(stream, { ImageCaptureCtor, doc });
        ensureAlive();
        const objectUrl = URLObj.createObjectURL(blob);
        createdObjectUrls.add(objectUrl);
        return objectUrl;
      } catch (err) {
        if (typeof err?.code === "string") throw err;
        // The browser refuses with a `DOMException`, whose `code` is a legacy number.
        throw makeError("CameraUnavailable", `camera capture failed: ${err?.message ?? err}`);
      } finally {
        // `capturing` admits one capture at a time, so this is the only stream in flight.
        activeCaptureStream = null;
        capturing = false;
        if (stream) {
          stopStreamTracks(stream);
        }
      }
    },

    trackedObjectUrlCount() {
      return createdObjectUrls.size;
    },

    destroy() {
      if (destroyed) return;
      destroyed = true;
      capturing = false;
      const stream = activeCaptureStream;
      activeCaptureStream = null;
      stopStreamTracks(stream);
      for (const url of createdObjectUrls) {
        if (URLObj && typeof URLObj.revokeObjectURL === "function") {
          URLObj.revokeObjectURL(url);
        }
      }
      createdObjectUrls.clear();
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
  return createCameraMediaSession(context);
}
