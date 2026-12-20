declare global {
  interface ImportMeta {
    readonly storage: {
      readonly fs: {
        readonly directories: { readonly data: 'app:/data', readonly cache: 'app:/cache' };
        readFile(path: string): Promise<ArrayBuffer>;
        writeFile(path: string, data: ArrayBuffer | Uint8Array): Promise<void>;
        atomicWriteFile(path: string, data: ArrayBuffer | Uint8Array): Promise<void>;
        appendFile(path: string, data: ArrayBuffer | Uint8Array): Promise<void>;
        readdir(directory: string): Promise<string[]>;
        rm(path: string): Promise<void>;
      };
    };
  }
}
