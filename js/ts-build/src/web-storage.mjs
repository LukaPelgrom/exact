// One database per app on this origin. The browser serializes read-write
// transactions on the files store, including across tabs.
const database = __EXACT_DATABASE_NAME__;
const directories = Object.freeze({data: 'app:/data', cache: 'app:/cache'});

function file(path) {
  const split = path.lastIndexOf('/');
  const directory = path.slice(0, split);
  const name = path.slice(split + 1);
  if (!Object.values(directories).includes(directory) || !name || name === '.' || name === '..'
      || /[\\\x00-\x1f\x7f]/.test(name)) {
    throw new TypeError('Use a filename directly under app:/data or app:/cache');
  }
  return [directory, name];
}

// Resolve writes only when the transaction commits. The database connection
// belongs to this operation, so a retired page cannot block a later upgrade.
function transact(mode, start) {
  return new Promise((resolve, reject) => {
    const open = indexedDB.open(database, 1);
    open.onupgradeneeded = () => open.result.createObjectStore('files');
    open.onerror = () => reject(open.error);
    open.onsuccess = () => {
      const db = open.result;
      try {
        const tx = db.transaction('files', mode);
        const answer = start(tx.objectStore('files'));
        tx.onabort = () => reject(tx.error);
        tx.oncomplete = () => {
          try {
            resolve(answer?.());
          } catch (error) {
            reject(error);
          }
        };
      } catch (error) {
        reject(error);
      } finally {
        db.close();
      }
    };
  });
}

async function readFile(path) {
  const key = file(path);
  return transact('readonly', store => {
    const request = store.get(key);
    return () => {
      if (request.result === undefined) throw new DOMException('File does not exist', 'NotFoundError');
      return request.result;
    };
  });
}

async function readdir(directory) {
  if (!Object.values(directories).includes(directory)) throw new TypeError('Unknown app directory');
  return transact('readonly', store => {
    const keys = store.getAllKeys(IDBKeyRange.bound([directory], [directory, []]));
    return () => keys.result.map(key => key[1]);
  });
}

async function rm(path) {
  const key = file(path);
  return transact('readwrite', store => { store.delete(key); });
}

function snapshot(data) {
  if (data instanceof Uint8Array) return new Uint8Array(data).buffer;
  if (data instanceof ArrayBuffer) return data.slice(0);
  throw new TypeError('Supply an ArrayBuffer or Uint8Array');
}

async function writeFile(path, data) {
  const key = file(path);
  const bytes = snapshot(data);
  return transact('readwrite', store => { store.put(bytes, key); });
}

async function appendFile(path, data) {
  const key = file(path);
  const tail = snapshot(data);
  return transact('readwrite', store => {
    const previous = store.get(key);
    previous.onsuccess = () => {
      const head = new Uint8Array(previous.result);
      const bytes = new Uint8Array(head.length + tail.byteLength);
      bytes.set(head);
      bytes.set(new Uint8Array(tail), head.length);
      store.put(bytes.buffer, key);
    };
  });
}

const fs = Object.freeze({directories, readFile, writeFile, atomicWriteFile: writeFile, appendFile, readdir, rm});
const storage = Object.freeze({fs});
export { storage as 'import.meta.storage' };
