import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
// Big folders this page does not use: watching a build's output stops the server from answering.
const ignored = ["**/src-tauri/**", "**/.venv/**", "**/worker/**", "**/docs/**"];
export default defineConfig({ root: ".", plugins: [react()], server: { port: 1430, strictPort: true, watch: { ignored } }, build: { target: "esnext" }, esbuild: { target: "esnext" }, optimizeDeps: { esbuildOptions: { target: "esnext" } } });
