import { defineConfig } from "vite";

// Tauri expects a fixed port in development and the built files in ../dist.
export default defineConfig({
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  build: { target: ["es2021", "chrome105", "safari15"], outDir: "dist", emptyOutDir: true },
});
