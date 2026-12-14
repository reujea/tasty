// Runs once per frame. Only the operation is reported, never its content.
(() => {
    "use strict";
    let active = true;
    const post = name => {
        if (!active) return;
        try {
            if (window.chrome?.webview) window.chrome.webview.postMessage(name);
            else window.webkit.messageHandlers[name].postMessage(null);
        } catch (_) { /* Notification support is optional. */ }
    };
    window.addEventListener("pagehide", () => { active = false; }, true);
    window.addEventListener("pageshow", () => { active = true; }, true);
    const wrap = (target, name, decorate) => {
        try {
            const original = target?.[name];
            if (typeof original !== "function") return;
            Object.defineProperty(target, name, {
                ...Object.getOwnPropertyDescriptor(target, name),
                value: decorate(original)
            });
        } catch (_) { /* Leave non-configurable APIs alone. */ }
    };
    for (const name of ["write", "writeText"]) {
        wrap(window.Clipboard?.prototype, name, original => function (...args) {
            const result = Reflect.apply(original, this, args);
            result.then(() => post("tastyCopy"), () => {});
            return result;
        });
    }
    let depth = 0;
    wrap(window.Document?.prototype, "execCommand", original => function (...args) {
        const cmd = typeof args[0] === "string" ? args[0].toLowerCase() : "";
        if (cmd !== "copy" && cmd !== "cut") return Reflect.apply(original, this, args);
        ++depth;
        try {
            const ok = Reflect.apply(original, this, args);
            if (ok === true) post(cmd === "cut" ? "tastyCut" : "tastyCopy");
            return ok;
        } finally {
            --depth;
        }
    });
    // WebKitGTK observes native edits in its web extension, even with scripts disabled.
    if (!__NATIVE_EVENTS__) return;
    for (const type of ["copy", "cut"]) {
        window.addEventListener(type, event => {
            if (!event.isTrusted || depth || !active) return;
            const el = document.activeElement;
            const field = el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement;
            if (type === "cut" && !(field ? !el.readOnly && !el.disabled : el?.isContentEditable)) return;
            const selected = field ? el.selectionEnd > el.selectionStart : window.getSelection()?.isCollapsed === false;
            if (!selected) return;
            setTimeout(() => {
                if (!event.defaultPrevented) post(type === "cut" ? "tastyCut" : "tastyCopy");
            }, 0);
        }, true);
    }
})();
