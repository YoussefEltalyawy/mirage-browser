import { resolve } from "node:path";
import { defineConfig } from "vite";
import solid from "vite-plugin-solid";

export default defineConfig({
  plugins: [solid()],
  clearScreen: false,
  server: { port: 1430, strictPort: true },
  build: {
    target: "chrome120",
    cssMinify: true,
    modulePreload: false,
    reportCompressedSize: false,
    rollupOptions: {
      input: {
        main: resolve(__dirname, "index.html"),
        pdf: resolve(__dirname, "pdf.html"),
      },
    },
  },
});
