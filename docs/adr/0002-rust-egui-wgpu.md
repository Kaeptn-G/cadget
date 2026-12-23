# Rust + egui + wgpu, not a web UI

The app is a single native Rust binary with an egui UI and wgpu rendering. Tauri (Rust core + web UI + three.js) was the main alternative and would allow arbitrary HTML/JS panels written by an agent, but it depends on the OS webview (WebKitGTK on Linux is unreliable for WebGL), needs mesh transfer across an IPC boundary and splits the code into two languages. We accept that user-defined Panels are limited to a fixed widget set in exchange for a lightweight, robust, single-language app.
