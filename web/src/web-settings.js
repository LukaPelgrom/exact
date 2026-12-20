// Rows hold the slot index, key and decoder. Named settings also carry imports and an optional window flag.
// Compare lists by content without serializing unchanged scalar drafts.
function persistSnapshot(value) {
  return Array.isArray(value) ? JSON.stringify(value) : value;
}
/*settings{*/const SETTING_BYTES = 16384;
function fitsSetting(text) {
  return text.length <= SETTING_BYTES && new TextEncoder().encode(text).length <= SETTING_BYTES;
}/*}else{*//*}settings*/
function persistDecode(row, raw/*legacy{*/, path/*}else{*//*}legacy*/) {
  if (raw === null) return undefined;
  /*settings{*/if (/*legacy{*/!path && /*}else{*//*}legacy*/row[3] && !fitsSetting(raw)) return undefined;/*}else{*//*}settings*/
  try {
    let item = JSON.parse(raw);
    /*legacy{*/if (path) for (const field of path) {
      if (item === null || typeof item !== 'object' || !Object.hasOwn(item, field)) return undefined;
      item = item[field];
    }/*}else{*//*}legacy*/
    const result = row[2](item);
    /*legacy{*/if (path && result !== undefined && !fitsSetting(JSON.stringify(result))) return undefined;/*}else{*//*}legacy*/
    return result;
  } catch { return undefined; }
}
function persistHydrate(index, initial) {
  const row = PERSIST_SLOTS.find(r => r[0] === index);
  if (!row) return initial;
  /*origin{*/row.initial = initial;/*}else{*//*}origin*/
  const key = row[1];
  let value;
  try {
    const storage = /*window{*/row[4] ? globalThis.sessionStorage : /*}else{*//*}window*/globalThis.localStorage;
    const current = storage.getItem(key);
    value = persistDecode(row, current);
    /*settings{*/if (current === null && row[3]) {
      value = persistDecode(row, storage.getItem(key + ':import'));
      /*legacy{*/if (value === undefined) {
        for (const [source, path] of row[3]) {
          value = persistDecode(row, storage.getItem(source), path);
          if (value === undefined) continue;
          // A choice made concurrently by another page always owns the primary key.
          try { storage.setItem(key + ':import', JSON.stringify(value)); } catch {}
          break;
        }
      }/*}else{*//*}legacy*/
    }/*}else{*//*}settings*/
  } catch {}
  if (value === undefined) value = initial;
  row.saved = persistSnapshot(value);
  return value;
}
/*origin{*/function persistChange({storageArea, key, newValue}) {
  if (hidden || !r.isConnected) return;
  const updates = [];
  try {
    if (storageArea !== globalThis.localStorage) return;
    for (const row of PERSIST_SLOTS) {
      /*window{*/if (row[4]) continue;/*}else{*//*}window*/
      if (key !== null && key !== row[1]) continue;
      // A newer write can overtake a queued change, even a clear.
      if (storageArea.getItem(row[1]) !== newValue) continue;
      const value = newValue === null ? row.initial : persistDecode(row, newValue);
      if (value === undefined) continue;
      const next = persistSnapshot(value);
      if (next !== row.saved) updates.push([row, value, next, row.saved]);
    }
  } catch { return; }
  if (!updates.length) return;
  // persistSave runs inside the turn. Stage its comparison value and undo it on refusal.
  const result = turn(() => {
    for (const [row, value, next] of updates) {
      row.saved = next;
      write(row[0], value);
    }
  });
  if (result !== 'Accepted') {
    for (const [row, , , previous] of updates) row.saved = previous;
  }
}
addEventListener('storage', persistChange);
/*}else{*//*}origin*/
function persistSave() {
  const values = read();
  for (const row of PERSIST_SLOTS) {
    const [index, key] = row;
    try {
      const value = values[index];
      const next = persistSnapshot(value);
      if (next === undefined || row.saved === next) continue;
      /*settings{*/const stable = row[3];/*}else{*//*}settings*/
      const limit = /*settings{*/stable ? SETTING_BYTES : /*}else{*//*}settings*/65536;
      // Even without escapes, JSON adds two quotes. UTF-8 needs at least one byte per code unit.
      if (typeof value === 'string' && value.length + 2 > limit) continue;
      const json = Array.isArray(value) ? next : JSON.stringify(value);
      if (/*settings{*/stable ? !fitsSetting(json) : /*}else{*//*}settings*/json.length > limit) continue;
      /*window{*/(row[4] ? globalThis.sessionStorage : globalThis.localStorage)/*}else{*/globalThis.localStorage/*}window*/.setItem(key, json);
      // A refused write must still be eligible on the next accepted turn.
      row.saved = next;
    } catch {}
  }
}
