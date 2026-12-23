/*login{*//*}else{*/let pickerHost;
/*}login*/function fileChange(handler, read/*input{*/ = ({target, type}) => {
  const files = structuredClone(target.files);
  // The browser fires input then change. A listener added during input runs
  // after any bound change action has read the files and cleared the picker.
  const clear = () => target.value &&= '';
  if (type === 'input') target.addEventListener('change', clear, {once: true});
  else clear();
  return {target, files};
}/*}else{*//*}input*/) {
  return async function (event) {
    event.stopPropagation();
    const data = read(event), node = data.target, key = node._k ?? node.dataset.k;
    /*login{*/if (accountHold) return;
    const gen = accountGen, host = await $modReady;
    if (gen !== accountGen) return;
    const app = await host.dataSources();
    if (gen !== accountGen) return;/*}else{*/const app = pickerHost ??= await (await $modReady).dataSources();/*}login*/
    if (!node.isConnected || node._retired || !r.contains(node) || (node._k ?? node.dataset.k) !== key) return;
    if (!app.pickFiles) throw Error('Provide pickFiles on app-sources');
    return handler.call(this, {...data, picked: app.pickFiles(data.files), stopPropagation() {}});
  };
}
/*drop{*/function readDrop(event) {
  // Capture the files while the browser still allows access to the transfer.
  const node = event.currentTarget, box = node.getBoundingClientRect();
  const {clientX, clientY, shiftKey, ctrlKey, altKey, metaKey, dataTransfer} = event;
  return {
    target: node, files: Array.from(dataTransfer.files), types: Array.from(dataTransfer.types),
    offsetX: clientX - box.left - node.clientLeft, offsetY: clientY - box.top - node.clientTop,
    clientX, clientY, shiftKey, ctrlKey, altKey, metaKey,
  };
}
/*}else{*//*}drop*/
