// Daemon JSON-RPC through the Tauri shell (09 §1: `rpc(method, params)` command).
import { invoke } from '@tauri-apps/api/core';

export function rpc<T = unknown>(method: string, params: unknown = {}): Promise<T> {
  return invoke<T>('rpc', { method, params });
}
