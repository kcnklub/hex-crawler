// Real text boxes over the ones the menu draws, because a phone opens its keyboard only for
// those: the functions src/text_box.rs imports. Loaded after miniquad's gl.js, whose canvas,
// wasm_memory, wasm_exports and miniquad_add_plugin it uses.
"use strict";

(function () {
    const ENTER = 257;
    // In the order of menu.rs's Field.
    const boxes = ["name-box", "code-box"].map(function (id) {
        return { input: document.getElementById(id), edited: false };
    });
    let staged = new Uint8Array(0);

    function close_keyboard() {
        if (boxes.some((box) => box.input === document.activeElement)) {
            canvas.focus({ preventScroll: true });
        }
    }

    for (const box of boxes) {
        const input = box.input;
        const edited = () => { box.edited = true; };
        input.addEventListener("focus", edited);
        input.addEventListener("input", edited);
        // The menu draws its caret after the last letter.
        input.addEventListener("click", function () {
            input.setSelectionRange(input.value.length, input.value.length);
        });
        // gl.js cancels every paste that reaches the window.
        input.addEventListener("paste", (event) => event.stopPropagation());
        input.addEventListener("keydown", function (event) {
            if (event.key !== "Enter") return;
            close_keyboard();
            wasm_exports.key_down(ENTER, 0, false);
            wasm_exports.key_up(ENTER, 0);
        });
    }
    // gl.js cancels touches on the canvas, so they do not take the focus by themselves.
    canvas.addEventListener("touchend", close_keyboard);

    function show(field, x, y, w, h, ptr, len) {
        const input = boxes[field].input;
        input.hidden = false;
        input.style.left = x + "px";
        input.style.top = y + "px";
        input.style.width = w + "px";
        input.style.height = h + "px";
        // Writing to a box while it is typed in breaks a phone keyboard's word suggestions.
        if (input !== document.activeElement) {
            input.value = new TextDecoder().decode(new Uint8Array(wasm_memory.buffer, ptr, len));
        }
    }

    function hide() {
        close_keyboard();
        for (const box of boxes) box.input.hidden = true;
    }

    function edited(field) {
        const box = boxes[field];
        if (!box.edited) return -1;
        box.edited = false;
        staged = new TextEncoder().encode(box.input.value);
        return staged.length;
    }

    function take(ptr) {
        new Uint8Array(wasm_memory.buffer, ptr, staged.length).set(staged);
    }

    miniquad_add_plugin({
        register_plugin: function (importObject) {
            importObject.env.hex_text_box_show = show;
            importObject.env.hex_text_box_hide = hide;
            importObject.env.hex_text_box_edited = edited;
            importObject.env.hex_text_box_take = take;
        },
        name: "hex_text_box",
        version: 1,
    });
})();
