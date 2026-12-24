import { spawnSync } from "node:child_process";
import {
  cpSync,
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  rmSync,
} from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const ffDist = resolve(root, "dist/firefox");
const stageDir = resolve(root, "dist/_ff_sign_stage");
const signedDir = resolve(root, "signed");
const envAmoPath = resolve(root, ".env.amo");

function loadAmoCreds() {
  let issuer = (process.env.AMO_JWT_ISSUER || "").trim();
  let secret = (process.env.AMO_JWT_SECRET || "").trim();
  if ((!issuer || !secret) && existsSync(envAmoPath)) {
    const raw = readFileSync(envAmoPath, "utf8").replace(/^\uFEFF/, "");
    for (const line of raw.split(/\r?\n/)) {
      const trimmed = line.trim();
      if (!trimmed || trimmed.startsWith("#")) continue;
      const eq = trimmed.indexOf("=");
      if (eq < 0) continue;
      const k = trimmed.slice(0, eq).trim();
      const v = trimmed.slice(eq + 1).trim().replace(/^["']|["']$/g, "");
      if (k === "AMO_JWT_ISSUER" && !issuer) issuer = v;
      if (k === "AMO_JWT_SECRET" && !secret) secret = v;
    }
  }
  return { issuer, secret };
}

function main() {
  const { issuer, secret } = loadAmoCreds();
  if (!issuer || !secret) {
    console.error(
      "Missing AMO_JWT_ISSUER / AMO_JWT_SECRET (set env vars or create browser-extension/.env.amo)."
    );
    process.exit(1);
  }
  if (!existsSync(join(ffDist, "manifest.json"))) {
    console.error("dist/firefox/manifest.json not found. Run `npm run build` first.");
    process.exit(1);
  }

  rmSync(stageDir, { recursive: true, force: true });
  mkdirSync(stageDir, { recursive: true });
  mkdirSync(signedDir, { recursive: true });

  for (const entry of readdirSync(ffDist)) {
    if (entry.toLowerCase().endsWith(".xpi")) continue;
    cpSync(join(ffDist, entry), join(stageDir, entry), { recursive: true });
  }

  const prevXpis = new Set(
    readdirSync(signedDir).filter((f) => f.toLowerCase().endsWith(".xpi"))
  );

  // Pass credentials strictly via environment variables (never CLI flags).
  const npxCmd = process.platform === "win32" ? "npx.cmd" : "npx";
  const channel = process.env.AMO_CHANNEL || "unlisted";
  const result = spawnSync(
    npxCmd,
    [
      "--yes",
      "web-ext",
      "sign",
      "--channel",
      channel,
      "--source-dir",
      stageDir,
      "--artifacts-dir",
      signedDir,
    ],
    {
      stdio: "inherit",
      env: {
        ...process.env,
        WEB_EXT_API_KEY: issuer,
        WEB_EXT_API_SECRET: secret,
      },
      shell: process.platform === "win32",
    }
  );

  rmSync(stageDir, { recursive: true, force: true });

  if (result.status !== 0) {
    process.exit(result.status ?? 1);
  }

  const newXpis = readdirSync(signedDir).filter(
    (f) => f.toLowerCase().endsWith(".xpi") && !prevXpis.has(f)
  );
  if (newXpis.length > 0) {
    for (const old of prevXpis) {
      rmSync(join(signedDir, old), { force: true });
    }
    console.log(`Signed XPI ready: ${newXpis.join(", ")}`);
  } else {
    console.log("web-ext sign completed.");
  }
}

main();
