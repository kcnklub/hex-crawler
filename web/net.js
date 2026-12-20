// The browser build's connection to the relay: the WebSocket functions src/net.rs imports.
// Loaded after miniquad's gl.js, whose wasm_memory and miniquad_add_plugin it uses.
"use strict";

(function () {
    const CONNECTING = 0, OPEN = 1, CLOSED = 2, NEVER_OPENED = 3;
    const sockets = new Map();
    let next_id = 1;
    let staged = new Uint8Array(0);
    const encoder = new TextEncoder();
    const decoder = new TextDecoder();

    function read_text(ptr, len) {
        return decoder.decode(new Uint8Array(wasm_memory.buffer, ptr, len));
    }

    // Rust asks for the length first, makes room, then calls take to copy the bytes in.
    function stage(text) {
        staged = encoder.encode(text);
        return staged.length;
    }

    function take(ptr) {
        new Uint8Array(wasm_memory.buffer, ptr, staged.length).set(staged);
    }

    function relay() {
        const scheme = location.protocol === "https:" ? "wss:" : "ws:";
        return stage(scheme + "//" + location.host);
    }

    function open(ptr, len) {
        const id = next_id++;
        const socket = { ws: null, opened: false, closed: false, reason: "", inbox: [] };
        sockets.set(id, socket);
        try {
            socket.ws = new WebSocket(read_text(ptr, len));
        } catch (error) {
            socket.closed = true;
            return id;
        }
        socket.ws.onopen = function () {
            socket.opened = true;
        };
        socket.ws.onmessage = function (event) {
            if (typeof event.data === "string") {
                socket.inbox.push(event.data);
            } else {
                socket.ws.close(1003, "Text messages only.");
            }
        };
        socket.ws.onclose = function (event) {
            socket.closed = true;
            socket.reason = event.reason;
        };
        return id;
    }

    function state(id) {
        const socket = sockets.get(id);
        if (socket === undefined) return NEVER_OPENED;
        if (socket.closed) return socket.opened ? CLOSED : NEVER_OPENED;
        return socket.opened ? OPEN : CONNECTING;
    }

    function buffered(id) {
        const socket = sockets.get(id);
        return socket && socket.ws ? socket.ws.bufferedAmount : 0;
    }

    function send(id, ptr, len) {
        const socket = sockets.get(id);
        if (socket && socket.opened && !socket.closed) socket.ws.send(read_text(ptr, len));
    }

    function recv(id) {
        const socket = sockets.get(id);
        if (socket === undefined || socket.inbox.length === 0) return -1;
        return stage(socket.inbox.shift());
    }

    function reason(id) {
        const socket = sockets.get(id);
        return stage(socket ? socket.reason : "");
    }

    function close(id) {
        const socket = sockets.get(id);
        if (socket && socket.ws) socket.ws.close();
    }

    function free(id) {
        close(id);
        sockets.delete(id);
    }

    // A hidden tab draws no frames, so the game's own pings stop; these keep the relay from
    // timing the player out while they are in another tab.
    setInterval(function () {
        if (!document.hidden) return;
        for (const socket of sockets.values()) {
            if (socket.opened && !socket.closed) socket.ws.send("ping");
        }
    }, 2000);

    miniquad_add_plugin({
        register_plugin: function (importObject) {
            importObject.env.hex_net_relay = relay;
            importObject.env.hex_net_open = open;
            importObject.env.hex_net_state = state;
            importObject.env.hex_net_buffered = buffered;
            importObject.env.hex_net_send = send;
            importObject.env.hex_net_recv = recv;
            importObject.env.hex_net_reason = reason;
            importObject.env.hex_net_take = take;
            importObject.env.hex_net_close = close;
            importObject.env.hex_net_free = free;
        },
        name: "hex_net",
        version: 1,
    });
})();
