// Return a decision, never document text or clipboard data.
(() => {
    try {
        const op = "__ACTION__";
        let doc = document;
        if (!doc.hasFocus()) return "stale";
        let el = doc.activeElement;
        for (let i = 0; i < 32; ++i) {
            if (el?.shadowRoot?.activeElement) el = el.shadowRoot.activeElement;
            else if (el?.localName === "iframe" || el?.localName === "frame") {
                doc = el.contentDocument;
                if (!doc) return "unknown";
                el = doc.activeElement;
            } else break;
        }
        if (!el || !doc.hasFocus()) return "stale";
        if (op === "undo" || op === "redo")
            return doc.queryCommandEnabled(op) ? "run" : "pass";
        const field = el.localName === "textarea" || el.localName === "input";
        const writable = field ? !el.readOnly && !el.disabled &&
            !["checkbox","radio","button","reset","submit","image","file","hidden","range","color"].includes(el.type)
            : el.isContentEditable || doc.designMode === "on";
        if (op === "paste") return writable ? "run" : "pass";
        if (op === "cut" && !writable) return "pass";
        if (field && el.selectionStart != null) {
            if (op === "selectAll")
                return el.selectionStart === 0 && el.selectionEnd === el.value.length ? "pass" : "run";
            return el.selectionEnd > el.selectionStart ? "run" : "pass";
        }
        if (op === "selectAll" || field || el.shadowRoot || el.localName.includes("-")) return "unknown";
        const selection = doc.getSelection();
        if (!selection) return "unknown";
        return selection.isCollapsed ? "pass" : "run";
    } catch (_) { return "unknown"; }
})();
