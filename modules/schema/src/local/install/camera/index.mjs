const constraints = { video: { facingMode: { ideal: 'environment' } }, audio: false };

export async function requestCamera() {
  try {
    const stream = await navigator.mediaDevices.getUserMedia(constraints);
    for (const track of stream.getTracks()) track.stop();
    return true;
  } catch {
    return false;
  }
}

class CameraPreview {
  constructor({element, events}) {
    const video = element.ownerDocument.createElement('video');
    video.muted = true;
    video.playsInline = true;
    video.style.cssText = 'width:100%;height:100%;object-fit:cover;display:block';
    element.append(video);
    this.video = video;
    this.start(events);
  }

  async start(events) {
    try {
      const stream = await navigator.mediaDevices.getUserMedia(constraints);
      if (!this.video) {
        for (const track of stream.getTracks()) track.stop();
        return;
      }
      this.video.srcObject = stream;
      await this.video.play();
    } catch {
      if (!this.video) return;
      this.destroy();
      events.emit('unavailable', 'Camera unavailable');
    }
  }

  setProps() {}

  destroy() {
    if (!this.video) return;
    for (const track of this.video.srcObject?.getTracks() ?? []) track.stop();
    this.video.srcObject = null;
    this.video.remove();
    this.video = null;
  }
}

export const roster = { 'camera-preview': { view: CameraPreview } };
