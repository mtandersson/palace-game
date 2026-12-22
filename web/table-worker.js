// IndexedDB cloning and verification stay off the rendering thread.
function openCache() {
    return new Promise((resolve, reject) => {
        const request = indexedDB.open("palace-endgames", 1);
        request.onupgradeneeded = () => request.result.createObjectStore("tables");
        request.onerror = () => reject(request.error);
        request.onsuccess = () => resolve(request.result);
        request.onblocked = () => reject(new Error("Storage blocked"));
    });
}

async function transaction(operation, write = false) {
    const db = await openCache();
    try {
        return await new Promise((resolve, reject) => {
            const tx = db.transaction("tables", write ? "readwrite" : "readonly");
            const request = operation(tx.objectStore("tables"));
            tx.oncomplete = () => resolve(request.result);
            tx.onabort = () => reject(tx.error);
        });
    } finally { db.close(); }
}

async function verify(info, bytes) {
    postMessage({ status: "Verifying…" });
    if (!(bytes instanceof Uint8Array) || bytes.length !== info.size ||
        new TextDecoder().decode(bytes.subarray(0, 16)) !== "POVPK001" + info.magic) return false;
    const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
    return Array.from(digest, b => b.toString(16).padStart(2, "0")).join("") === info.sha;
}

async function download(info) {
    const response = await fetch("./tables/" + info.sha + ".packed", { cache: "no-store" });
    if (!response.ok) throw new Error("Download failed");
    const reader = response.body.getReader();
    const bytes = new Uint8Array(info.size);
    let at = 0, percent = -1;
    for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        if (at + value.length > bytes.length) throw new Error("Unexpected size");
        bytes.set(value, at);
        at += value.length;
        const next = Math.floor(100 * at / bytes.length);
        if (next !== percent) postMessage({ status: (percent = next) + "%" });
    }
    if (at !== info.size) throw new Error("Incomplete download");
    return bytes;
}

onmessage = async ({ data: { action, info } }) => {
    const key = info.name;
    try {
        if (action === "remove") {
            await transaction(store => store.delete(key), true);
            return postMessage({ status: "Not installed", done: true, saved: false });
        }
        if (action === "check") {
            const saved = !!await transaction(store => store.count(key));
            return postMessage({ status: saved ? "Saved" : "Not installed", done: true, saved });
        }
        const read = () => transaction(store => store.get(key));
        let entry = action === "download" ? null : await read();
        if (entry?.version !== info.sha || !(entry.blob instanceof Blob)) {
            const space = await navigator.storage?.estimate?.().catch(() => null);
            if (space && space.quota - space.usage < info.size) {
                throw new DOMException("Storage full", "QuotaExceededError");
            }
            postMessage({ status: "Downloading…" });
            const bytes = await download(info);
            if (!await verify(info, bytes)) throw new Error("Invalid table");
            postMessage({ status: "Saving…" });
            const blob = new Blob([bytes]);
            await transaction(store => store.put({ version: info.sha, blob }, key), true);
            // Reopen the stored Blob so the game never retains the download buffer.
            entry = await read();
        }
        const { blob, version } = entry;
        if (version !== info.sha || blob.size !== info.size) throw new Error("Invalid cache");
        const header = await blob.slice(0, 36).arrayBuffer();
        const end = 36 + 33 * new DataView(header).getUint32(24, true);
        if (end > 16 * 1024 * 1024 ||
            new TextDecoder().decode(header.slice(0, 16)) !== "POVPK001" + info.magic) {
            throw new Error("Invalid index");
        }
        const bytes = new Uint8Array(await blob.slice(0, end).arrayBuffer());
        postMessage({ status: "Saved", done: true, saved: true, bytes, blob }, [bytes.buffer]);
    } catch (error) {
        const status = error?.name === "QuotaExceededError" ? "Storage full" : error?.message || "Unavailable";
        postMessage({ status, error: true, done: true });
    }
};
