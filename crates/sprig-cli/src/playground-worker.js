// The published playground's renderer: runs sprig-web.wasm, a WASI command, once per page drawn. It gets
// {name, width, height, scale, time, html} and answers {result, pixels} or {error}.
//
// Only what the command uses of WASI is here: its arguments, stdin, stdout and stderr, the clocks, random
// bytes, and exiting. It has no files: every other call fails with ENOSYS, and asking for preopened
// directories finds none.
"use strict";

const ESUCCESS = 0, EBADF = 8, ENOSYS = 52;
// Compiled from the bytes, not streamed, so a server that labels it with the wrong type still works.
const module = fetch("sprig-web.wasm").then((r) => {
  if (!r.ok) throw new Error(`can't load sprig-web.wasm: ${r.status} ${r.statusText}`);
  return r.arrayBuffer();
}).then((bytes) => WebAssembly.compile(bytes));

class Exit {
  constructor(code) { this.code = code; }
}

function run(mod, args, stdin) {
  const encoder = new TextEncoder();
  const argv = args.map((a) => encoder.encode(a + "\0"));
  const stdout = [], stderr = [];
  let read = 0, memory = null;
  const view = () => new DataView(memory.buffer);
  const bytes = (ptr, len) => new Uint8Array(memory.buffer, ptr, len);
  const iovecs = (iovs, count) => {
    const v = view(), list = [];
    for (let i = 0; i < count; i++) list.push([v.getUint32(iovs + i * 8, true), v.getUint32(iovs + i * 8 + 4, true)]);
    return list;
  };
  const wasi = {
    args_sizes_get(count, size) {
      view().setUint32(count, argv.length, true);
      view().setUint32(size, argv.reduce((n, a) => n + a.length, 0), true);
      return ESUCCESS;
    },
    args_get(pointers, buffer) {
      for (const [i, a] of argv.entries()) {
        view().setUint32(pointers + i * 4, buffer, true);
        bytes(buffer, a.length).set(a);
        buffer += a.length;
      }
      return ESUCCESS;
    },
    environ_sizes_get(count, size) {
      view().setUint32(count, 0, true);
      view().setUint32(size, 0, true);
      return ESUCCESS;
    },
    environ_get() { return ESUCCESS; },
    fd_prestat_get() { return EBADF; },
    fd_read(fd, iovs, count, nread) {
      if (fd !== 0) return EBADF;
      let n = 0;
      for (const [ptr, len] of iovecs(iovs, count)) {
        const chunk = stdin.subarray(read, read + len);
        bytes(ptr, chunk.length).set(chunk);
        read += chunk.length;
        n += chunk.length;
        if (chunk.length < len) break;
      }
      view().setUint32(nread, n, true);
      return ESUCCESS;
    },
    fd_write(fd, iovs, count, nwritten) {
      const to = fd === 1 ? stdout : fd === 2 ? stderr : null;
      if (!to) return EBADF;
      let n = 0;
      for (const [ptr, len] of iovecs(iovs, count)) {
        to.push(bytes(ptr, len).slice());
        n += len;
      }
      view().setUint32(nwritten, n, true);
      return ESUCCESS;
    },
    clock_time_get(id, _precision, time) {
      // 0 is the real time clock; the rest count from when the worker started, in nanoseconds.
      const ns = id === 0 ? BigInt(Date.now()) * 1000000n : BigInt(Math.round(performance.now() * 1e6));
      view().setBigUint64(time, ns, true);
      return ESUCCESS;
    },
    clock_res_get(_id, res) {
      view().setBigUint64(res, 1000n, true);
      return ESUCCESS;
    },
    random_get(ptr, len) {
      for (let at = 0; at < len; at += 65536) crypto.getRandomValues(bytes(ptr + at, Math.min(65536, len - at)));
      return ESUCCESS;
    },
    sched_yield() { return ESUCCESS; },
    proc_exit(code) { throw new Exit(code); },
  };
  const imports = { wasi_snapshot_preview1: {} };
  for (const { module: from, name } of WebAssembly.Module.imports(mod)) {
    const table = (imports[from] ??= {});
    table[name] = from === "wasi_snapshot_preview1" && wasi[name] ? wasi[name] : () => ENOSYS;
  }
  const instance = new WebAssembly.Instance(mod, imports);
  memory = instance.exports.memory;
  let code = 0;
  try {
    instance.exports._start();
  } catch (e) {
    if (e instanceof Exit) code = e.code;
    else {
      // A trap: a panic, whose message is on stderr.
      code = 101;
      stderr.push(encoder.encode(`\n(${e.message})`));
    }
  }
  return { code, stdout: concat(stdout), stderr: new TextDecoder().decode(concat(stderr)) };
}

function concat(chunks) {
  const out = new Uint8Array(chunks.reduce((n, c) => n + c.length, 0));
  let at = 0;
  for (const c of chunks) {
    out.set(c, at);
    at += c.length;
  }
  return out;
}

onmessage = async (e) => {
  const { name, width, height, scale, time, html } = e.data;
  try {
    const mod = await module;
    const args = ["sprig-web", name, String(width), String(height), String(scale), String(time)];
    const out = run(mod, args, new TextEncoder().encode(html));
    if (out.code !== 0) {
      postMessage({ error: out.stderr.trim() || `the renderer exited with status ${out.code}` });
      return;
    }
    const line = out.stdout.indexOf(10);
    const result = JSON.parse(new TextDecoder().decode(out.stdout.subarray(0, line)));
    const pixels = out.stdout.slice(line + 1).buffer;
    postMessage({ result, pixels }, [pixels]);
  } catch (err) {
    postMessage({ error: String(err && err.message || err) });
  }
};
