# Markit for the offline viewer

The WebAssembly export uses Markit's GFM renderer and the codehl grammar loader. The JS host installs packaged grammar JSON and themes before rendering. No workspace-provided grammar, filesystem lookup or network request is needed.

The bundled assets come from [Cangjie-TPC/markit, 875b2cad](https://gitcode.com/Cangjie-TPC/markit/tree/875b2cad2315d49ccd908081b4d62dfe4f657729/codehl/assets). The upstream [grammar inventory](https://gitcode.com/Cangjie-TPC/markit/blob/875b2cad2315d49ccd908081b4d62dfe4f657729/codehl/assets/grammars/README.md) identifies the VS Code extension grammars and project-owned grammars.

From apps/desktop, run `python3 tools/markit/assets.py /path/to/markit` with the above checkout. Run portable.py only on an isolated copy of the Cangjie packages, with export.cj and compile.py in the copy's root. With cjcj 0.0.8 on PATH, run `python3 compile.py` there. Copy out/markit.{wasm,mjs,d.mts} into src/pages/documents/engine together. The worker and WebView fallback use the same exported functions.

Check the C++ keyword and function colors in both a source file and a Markdown fence. Source lines must match the original after extracting text, including leading whitespace, punctuation, and repeated lines.

The export enables Mermaid diagrams, inline and display math, and highlighted
code in the same GFM bundle. Use a clean source export from the pinned revision
with seajson 1.5.0. The wasm32-js SDK lacks the native derivation macro.
The portable adapter expands equality for the Mermaid enums and fails on
unknown variant shapes. It preserves Mermaid's strict security mode and host
limits. Treat the resulting HTML as untrusted and sanitize it in the viewer.

On a Linux x64 build host with the cjcj 0.0.8 Wasm SDK, copy only the five
source trees and the three build files into a temporary directory. Source
the SDK's envsetup.sh and run the build in that directory. The compiler
builds up to three packages concurrently and can resume a failed build in
the same directory using package, compiler flag and dependency fingerprints.
Start a clean export after any SDK or adapter change.

From apps/desktop run `node tools/markit/check.mjs /path/to/out` before
copying the three generated files and `node tools/markit/check.mjs` again
afterwards. This loads the actual Wasm bytes and packaged grammar inventory
offline. The tests check native flowchart and sequence SVG, inline and block
MathML, C++ token colors, unsafe link rejection and instance reuse.
