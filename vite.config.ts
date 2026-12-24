import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [react()],
  // Die zweite Seite ist für den Browser auf dem Handy, siehe src-tauri/src/phone.rs.
  build: { rolldownOptions: { input: ["index.html", "phone.html"] } },
  clearScreen: false,
  server: { port: 1420, strictPort: true, watch: { ignored: ["**/src-tauri/**"] } },
});
