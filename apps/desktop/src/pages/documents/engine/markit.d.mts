/// <reference lib="esnext.disposable" />
export type CangjieWasmInput = WebAssembly.Module | ArrayBuffer | ArrayBufferView | URL | string | Response | Promise<Response>;
export interface LoadOptions {
  module?: CangjieWasmInput;
  imports?: WebAssembly.Imports;
  args?: string[];
  env?: Record<string, string>;
  initial?: number;
  maximum?: number;
}
export type CangjieWasmInitOptions = LoadOptions;
declare const pointerBrand: unique symbol;
export interface WasmPointer<T = unknown> { readonly offset: number; readonly [pointerBrand]: T }
export interface ByteView { readonly pointer: WasmPointer<"byte">; bytes(): Uint8Array }
export interface OwnedByteView extends ByteView { release(): void }
export declare function getWasmMemory(): WebAssembly.Memory;
export declare function byteView(pointer: WasmPointer, length: number, writable?: boolean): ByteView;
export declare function allocateByteView(length: number): OwnedByteView;
export declare function dispose(): void;

declare function cjFn1(ids: string, scope: string, body: string): void;
export { cjFn1 as installAsset };
declare function cjFn2(text: string): string;
export { cjFn2 as render };
export interface Instance {
  installAsset(ids: string, scope: string, body: string): void;
  render(text: string): string;
  dispose(): void;
  [Symbol.dispose]?(): void;
  readonly byteView: typeof byteView;
  readonly allocateByteView: typeof allocateByteView;
  readonly getWasmMemory: typeof getWasmMemory;
}
export declare function load(input?: CangjieWasmInput | LoadOptions): Promise<Instance>;
export default function init(input?: CangjieWasmInput | LoadOptions): Promise<void>;
