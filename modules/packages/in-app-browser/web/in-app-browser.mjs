export function implementation({root}) {
  const win = root.ownerDocument.defaultView;
  let cancel;
  let destroyed = false;

  return {
    async openBrowser({url}, signal) {
      if (destroyed || signal?.aborted) throw Error("Cancelled");
      if (cancel) throw Error("Busy");
      if (typeof url !== "string" || !/^https?:\/\/[^/\\?#]/i.test(url) ||
          /[\s\x00-\x1f\x7f\\]/.test(url) || new TextEncoder().encode(url).length > 4096)
        throw Error("InvalidURL");
      let destination;
      try { destination = new URL(url); }
      catch { throw Error("InvalidURL"); }
      if (win.document.hidden || win.navigator.userActivation?.isActive === false) throw Error("Unavailable");
      // Keep a handle to observe closure, but never expose the app to the destination.
      const tab = win.open("about:blank", "_blank");
      if (!tab) throw Error("Unavailable");
      try {
        tab.opener = null;
        tab.location.replace(destination.href);
      } catch (error) {
        tab.close();
        throw error;
      }
      return new Promise((resolve, reject) => {
        const finish = () => {
          win.clearInterval(timer);
          signal?.removeEventListener("abort", cancel);
          cancel = null;
        };
        const timer = win.setInterval(() => {
          if (!tab.closed) return;
          finish();
          resolve({dismissed: true});
        }, 200);
        cancel = () => {
          finish();
          tab.close();
          reject(Error("Cancelled"));
        };
        signal?.addEventListener("abort", cancel, {once: true});
      });
    },
    destroy() {
      destroyed = true;
      cancel?.();
    },
  };
}
