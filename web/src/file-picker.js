let pickerHost;
function fileChange(handler, read = e => ({target: e.target, files: e.target.files})) {
  return async function (event) {
    event.stopPropagation();
    const data = read(event), node = data.target, key = node._k ?? node.dataset.k;
    const app = pickerHost ??= await (await $modReady).dataSources();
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
