// fastmd.js - load the fastmd wasm module and render markdown with it.
// This is the only file that knows about pointers. Memory can grow during a call
// into wasm, so a fresh view of memory.buffer is taken after every call.

const FLAGS = {
  tables: 1,
  tasklists: 2,
  footnotes: 4,
  autolinks: 8,
  singleTilde: 16,
  safe: 32,
  frontMatter: 64,
};

async function sourceBytes(source) {
  if (typeof source === "string") {
    // arrayBuffer() ignores the content type, so a server sending the wrong
    // one for wasm does not matter
    const res = await fetch(source);
    if (!res.ok) throw new Error(`fastmd: could not fetch ${source}: ${res.status}`);
    return await res.arrayBuffer();
  }
  if (source instanceof Response) return await source.arrayBuffer();
  if (source instanceof ArrayBuffer) return source;
  if (ArrayBuffer.isView(source)) {
    // a view into a bigger buffer: hand out just the view's bytes
    return source.buffer.slice(source.byteOffset, source.byteOffset + source.byteLength);
  }
  throw new TypeError("fastmd: load() takes a URL, Response, ArrayBuffer or typed array");
}

export async function load(source) {
  const bytes = await sourceBytes(source);
  const { instance } = await WebAssembly.instantiate(bytes, {});
  const { alloc, render, html_len, memory } = instance.exports;
  const encoder = new TextEncoder();
  const decoder = new TextDecoder();

  return {
    render(markdown, options = {}) {
      let flags = 0;
      for (const [name, bit] of Object.entries(FLAGS)) {
        if (options[name]) flags |= bit;
      }
      const data = encoder.encode(markdown);
      const ptr = alloc(data.length);
      if (data.length > 0) {
        // alloc can grow the memory: fresh view after it
        new Uint8Array(memory.buffer).set(data, ptr);
      }
      const outPtr = render(ptr, data.length, flags);
      // render can grow the memory too: fresh view after it
      const len = html_len();
      return decoder.decode(new Uint8Array(memory.buffer, outPtr, len));
    },
  };
}
