export interface TauriEvent<T> {
  event: string;
  id: number;
  payload: T;
}

export type UnlistenFn = () => void;

export interface TauriCoreBridge {
  invoke: (cmd: string, args?: Record<string, unknown>) => Promise<unknown>;
  convertFileSrc: (filePath: string, protocol?: string) => string;
}

export interface TauriEventBridge {
  listen: <T>(
    event: string,
    handler: (event: TauriEvent<T>) => void,
  ) => Promise<UnlistenFn>;
}

export interface TauriGlobal {
  core?: TauriCoreBridge;
  event?: TauriEventBridge;
}

declare global {
  interface Window {
    __TAURI__?: TauriGlobal;
  }
}

export {};
