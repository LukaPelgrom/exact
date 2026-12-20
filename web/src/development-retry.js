(async () => {
  const check = document.currentScript;
  const root = check.parentElement;
  const activation = check.previousElementSibling;
  check.remove();
  if (root.sessionHost || !activation?.matches('script')) return;

  async function retry(script) {
    for (let attempt = 0; attempt < 2; attempt++) {
      const copy = document.createElement('script');
      for (const attr of script.attributes) copy.setAttribute(attr.name, attr.value);
      const loaded = new Promise(resolve => {
        copy.onload = () => resolve(true);
        copy.onerror = () => resolve(false);
      });
      copy.text = script.text;
      script.replaceWith(copy);
      if (!copy.src || await loaded) return true;
      script = copy;
    }
    script.remove();
    const navigation = performance.getEntriesByType('navigation')[0];
    if (navigation && navigation.type !== 'reload') {
      location.reload();
      return false;
    }
    console.error('Could not load development script', script.src);
    return true;
  }

  // A successful inspector removes its tag. Otherwise the activation waits for it.
  const table = activation.previousElementSibling;
  if (table?.hasAttribute('data-exact-inspector') && !await retry(table)) return;
  await retry(activation);
})();
