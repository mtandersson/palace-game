(() => {
    const rows = [];
    let active = -1;
    const panel = document.querySelector("#tables");

    function run(row, action) {
        row.worker?.terminate();
        row.bytes = row.blob = row.pending = null;
        row.blocks = new Map();
        row.revision++;
        row.button.disabled = row.remove.disabled = true;
        row.status.textContent = action === "download" ? "Downloading…" : "Checking…";
        if (active === row.id) document.querySelector("summary").textContent =
            row.info.name + " endgame · " + row.status.textContent;
        row.action = action;

        function update({ status, done, bytes, blob, saved, error }) {
            row.status.textContent = status;
            if (active === row.id) document.querySelector("summary").textContent =
                row.info.name + " endgame · " + status;
            if (!done) return;
            row.worker?.terminate();
            row.worker = null;
            if (saved !== undefined) row.saved = saved;
            if (bytes && active === row.id) {
                row.bytes = bytes;
                row.blob = blob;
                row.status.textContent = "Active";
                document.querySelector("summary").textContent = row.info.name + " endgame · Active";
            }
            row.button.textContent = "Retry";
            row.button.disabled = false;
            row.button.hidden = !error;
            row.remove.hidden = !row.saved;
            row.remove.disabled = false;
            row.button.onclick = () => run(row, action === "load" ? "download" : action);
        }

        function fail() { update({ status: "Storage unavailable", error: true, done: true }); }
        try {
            const worker = new Worker("./table-worker.js");
            row.worker = worker;
            worker.onmessage = event => {
                if (row.worker === worker) update(event.data);
            };
            worker.onerror = event => {
                event.preventDefault();
                if (row.worker === worker) fail();
            };
            worker.postMessage({ action, info: row.info });
        } catch { fail(); }
    }

    function select(id) {
        if (active === id) return;
        const previous = rows[active];
        active = id;
        if (previous?.bytes) {
            previous.bytes = previous.blob = previous.pending = null;
            previous.blocks.clear();
            previous.status.textContent = "Saved";
        }
        const row = rows[id];
        if (row && (!row.worker || row.action === "check")) run(row, "load");
    }

    // Only the index and up to four compressed frames are kept in JS arrays.
    // Wasm requests a missing frame again on the next animation frame.
    function readBlock(row, offset, len) {
        const pending = row.blob.slice(offset, offset + len).arrayBuffer();
        row.pending = pending;
        function failed() {
            if (row.pending !== pending) return;
            row.pending = row.blob = row.bytes = null;
            row.status.textContent = "Read failed";
            document.querySelector("summary").textContent = "Endgame unavailable";
            row.button.hidden = false;
        }
        const timeout = setTimeout(failed, 500);
        pending.then(buffer => {
            if (row.pending !== pending) return;
            if (buffer.byteLength !== len) return failed();
            if (row.blocks.size >= 4) row.blocks.delete(row.blocks.keys().next().value);
            row.blocks.set(offset, new Uint8Array(buffer));
            row.pending = null;
        }, failed).finally(() => clearTimeout(timeout));
    }

    miniquad_add_plugin({
        register_plugin({ env }) {
            env.table_select = select;
            env.table_revision = id => rows[id]?.bytes ? rows[id].revision : 0;
            env.table_size = id => rows[id]?.blob?.size || 0;
            env.table_pending = () => Number(!!rows[active]?.pending);
            env.table_read = (id, offset, ptr, len) => {
                const row = rows[id];
                if (!row?.blob || offset < 0 || len < 0 || offset + len > row.blob.size) return 0;
                const bytes = offset === 0 ? row.bytes : row.blocks.get(offset);
                if (bytes && bytes.length >= len) {
                    new Uint8Array(wasm_memory.buffer, ptr, len).set(bytes.subarray(0, len));
                    return 1;
                }
                if (!row.pending) readBlock(row, offset, len);
                return 0;
            };
        },
    });

    fetch("./tables.json").then(response => response.json()).then(infos => {
        for (const [id, info] of infos.entries()) {
            const line = document.createElement("section");
            line.innerHTML = '<strong></strong><span role="status"></span><button hidden>Retry</button><button hidden>Remove</button>';
            const [label, status, button, remove] = line.children;
            label.textContent = info.name + " · " + (info.size / 1e6).toFixed(1) + " MB";
            const row = { id, info, status, button, remove, revision: 0, saved: false };
            rows.push(row);
            remove.onclick = () => run(row, "remove");
            panel.append(line);
            run(row, active === id ? "load" : "check");
        }
    }).catch(() => { panel.textContent = "Tables unavailable. Play can continue."; });
})();
