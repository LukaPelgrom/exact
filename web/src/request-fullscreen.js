function requestFullscreenById(id, key) {
  focusById(id, key, async node => {
    if (node.getRootNode().fullscreenElement === node) return;
    try {
      await node.requestFullscreen();
    } catch (error) {
      console.warn('requestFullscreen failed', error);
    }
  });
}
