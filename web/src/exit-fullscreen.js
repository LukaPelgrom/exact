async function leaveFullscreen() {
  const node = r.getRootNode().fullscreenElement;
  if (!node || !r.contains(node)) return;
  try {
    await node.ownerDocument.exitFullscreen();
  } catch (error) {
    console.warn('exitFullscreen failed', error);
  }
}
