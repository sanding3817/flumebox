import { build } from "vite";
import { cpSync, existsSync, mkdirSync, readdirSync, rmSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const distDir = resolve(root, "dist");
const chromiumDir = resolve(distDir, "chromium");
const firefoxDir = resolve(distDir, "firefox");
const signedDir = resolve(root, "signed");

async function main() {
  // Clean dist/ so only chromium/ and firefox/ remain
  rmSync(distDir, { recursive: true, force: true });
  mkdirSync(chromiumDir, { recursive: true });

  // 1. Popup HTML/CSS/JS + public/ into dist/chromium/
  await build({
    configFile: resolve(root, "vite.config.ts"),
    logLevel: "info",
  });

  // 2. MV3 background script (single ESM bundle) into dist/chromium/
  await build({
    configFile: false,
    root,
    publicDir: false,
    logLevel: "info",
    build: {
      outDir: chromiumDir,
      emptyOutDir: false,
      target: "es2022",
      minify: false,
      lib: {
        entry: resolve(root, "src/background/background.ts"),
        formats: ["es"],
        fileName: () => "background.js",
      },
      rolldownOptions: {
        output: {
          codeSplitting: false,
        },
      },
    },
  });

  // 3. MV3 content script (classic single-file IIFE; no dynamic ESM imports) into dist/chromium/
  await build({
    configFile: false,
    root,
    publicDir: false,
    logLevel: "info",
    build: {
      outDir: chromiumDir,
      emptyOutDir: false,
      target: "es2022",
      minify: false,
      lib: {
        entry: resolve(root, "src/content/content.ts"),
        name: "CmdContentDetector",
        formats: ["iife"],
        fileName: () => "content.js",
      },
      rolldownOptions: {
        output: {
          codeSplitting: false,
        },
      },
    },
  });

  // 4. Remove Firefox-only manifest from dist/chromium/
  const extraFfManifest = resolve(chromiumDir, "manifest.firefox.json");
  if (existsSync(extraFfManifest)) {
    rmSync(extraFfManifest, { force: true });
  }

  // 5. Assemble dist/firefox/ reusing the exact compiled assets + Firefox MV3 manifest
  mkdirSync(firefoxDir, { recursive: true });
  for (const item of ["popup.html", "assets", "background.js", "content.js", "icons", "_locales"]) {
    cpSync(resolve(chromiumDir, item), resolve(firefoxDir, item), { recursive: true });
  }
  cpSync(resolve(root, "public/manifest.firefox.json"), resolve(firefoxDir, "manifest.json"));

  // 6. Auto-bundle AMO-signed *.xpi files from browser-extension/signed/ into dist/firefox/
  if (existsSync(signedDir)) {
    for (const file of readdirSync(signedDir)) {
      if (file.toLowerCase().endsWith(".xpi")) {
        cpSync(resolve(signedDir, file), resolve(firefoxDir, file));
      }
    }
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
