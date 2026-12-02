import init, { obfuscate, obfuscate_bytes, decode_source, identify } from './pkg/engine.js';

let luauModule;
async function createCompiler() {
  luauModule ??= import('./pkg/luau-web/index.js');
  const { LuauState } = await luauModule;
  return LuauState.createAsync();
}

const ready = init();
ready.then(() => self.postMessage({ type: 'ready' })).catch(error => self.postMessage({ type: 'init-error', error: String(error) }));
self.onmessage = async ({ data }) => {
  if (data.type === 'identify') {
    try { await ready; self.postMessage({ type: 'identification', result: JSON.parse(identify(data.source)) }); }
    catch (error) { self.postMessage({ type: 'identification-error', error: String(error) }); }
    return;
  }
  if (data.type === 'decode-source') {
    try { await ready; self.postMessage({type:'source-decoded',id:data.id,source:decode_source(data.bytes)}); }
    catch(error) {self.postMessage({type:'source-error',id:data.id,error:String(error)});}
    return;
  }
  if (data.type !== 'obfuscate') return;
  try {
    await ready;
    const start = performance.now();
    const state = await createCompiler();
    try {
      // loadstring compiles and loads a chunk. Its returned function is never called.
      const validate = source => {
        const result = state.loadstring(source, 'script.luau');
        return typeof result === 'string' ? result : null;
      };
      const settings = JSON.stringify(data.settings);
      const json = data.bytes
        ? obfuscate_bytes(data.bytes, settings, validate)
        : obfuscate(data.source, settings, validate);
      self.postMessage({ type: 'result', id: data.id, result: JSON.parse(json), duration: performance.now() - start });
    } finally {
      state.destroy();
    }
  } catch (error) {
    self.postMessage({ type: 'error', id: data.id, error: String(error), fatal: error instanceof WebAssembly.RuntimeError });
  }
};
