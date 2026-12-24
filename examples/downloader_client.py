#!/usr/bin/env python3
"""
Flumebox — Lightweight Python Control Client (v1 Protocol)
=========================================================================

Controls Flumebox via:
1. Local HTTP JSON-RPC (`app_data/.rpc_state.json`) when the GUI is running
   — enqueued jobs appear and update in real time inside the GUI window.
2. Automatic fallback to `media-crawler-cli.exe --json` (NDJSON streaming)
   when the GUI is closed or when streaming real-time download events directly.

Zero third-party dependencies (Python 3.9+ standard library only).
Aligned with `app_data/protocol_schema.json` (`v: 1`).
"""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
import urllib.error
import urllib.request
import uuid
from pathlib import Path
from typing import Any, Iterator

PROTOCOL_VERSION = 1


class DownloaderError(RuntimeError):
    """Structured v1 error returned by RPC or CLI."""

    def __init__(self, code: str, message: str) -> None:
        super().__init__(f"[{code}] {message}")
        self.code = code
        self.message = message


class CommonDownloaderClient:
    """
    Unified Python wrapper for Flumebox (v1 protocol).

    By default, RPC methods check `app_data/.rpc_state.json` to talk to a live
    GUI instance over `127.0.0.1` with `Authorization: Bearer <token>`.
    If the GUI is not running, methods automatically fall back to `media-crawler-cli.exe`.
    """

    def __init__(
        self,
        app_data_dir: str | Path = "./app_data",
        cli_path: str | Path | None = None,
        timeout: float = 60.0,
    ) -> None:
        self.app_data_dir = Path(app_data_dir)
        self.cli_path = Path(cli_path) if cli_path else self._detect_cli_binary()
        self.timeout = timeout

    @staticmethod
    def _detect_cli_binary() -> Path:
        root = Path(__file__).resolve().parent.parent
        candidates = [
            root / "target" / "release" / "media-crawler-cli.exe",
            root / "target" / "debug" / "media-crawler-cli.exe",
            root / "media-crawler-cli.exe",
        ]
        for cand in candidates:
            if cand.is_file():
                return cand
        return Path("media-crawler-cli.exe")

    def _read_rpc_state(self) -> dict[str, Any] | None:
        state_path = self.app_data_dir / ".rpc_state.json"
        if not state_path.is_file():
            return None
        try:
            text = state_path.read_text(encoding="utf-8-sig")
            data = json.loads(text)
            if isinstance(data, dict) and data.get("url") and data.get("token"):
                return data
        except Exception:
            return None
        return None

    def is_gui_rpc_running(self) -> bool:
        """Returns True if the GUI's local HTTP JSON-RPC server is reachable."""
        state = self._read_rpc_state()
        if not state:
            return False
        health_url = f"http://{state['host']}:{state['port']}/health"
        req = urllib.request.Request(
            health_url,
            headers={"Authorization": f"Bearer {state['token']}"},
            method="GET",
        )
        try:
            with urllib.request.urlopen(req, timeout=0.8) as resp:
                return resp.status == 200
        except Exception:
            return False

    def rpc_call(self, method: str, params: dict[str, Any] | None = None) -> Any:
        """Calls the running GUI HTTP JSON-RPC endpoint directly."""
        state = self._read_rpc_state()
        if not state:
            raise DownloaderError("rpc_unavailable", "app_data/.rpc_state.json not found")

        envelope = {
            "v": PROTOCOL_VERSION,
            "id": str(uuid.uuid4()),
            "method": method,
            "params": params if params is not None else {},
        }
        body = json.dumps(envelope).encode("utf-8")
        req = urllib.request.Request(
            state["url"],
            data=body,
            headers={
                "Content-Type": "application/json",
                "Authorization": f"Bearer {state['token']}",
            },
            method="POST",
        )
        try:
            with urllib.request.urlopen(req, timeout=self.timeout) as resp:
                parsed = json.loads(resp.read().decode("utf-8"))
        except urllib.error.HTTPError as exc:
            raise DownloaderError(f"http_{exc.code}", exc.read().decode("utf-8", errors="replace")) from exc
        except urllib.error.URLError as exc:
            raise DownloaderError("rpc_connection_failed", str(exc.reason)) from exc

        if parsed.get("error"):
            err = parsed["error"]
            raise DownloaderError(err.get("code", "rpc_error"), err.get("message", "unknown error"))
        return parsed.get("result")

    def _cli_json(self, args: list[str]) -> Any:
        cmd = [str(self.cli_path), "--app-data", str(self.app_data_dir), "--json", *args]
        proc = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8", errors="replace")
        out = proc.stdout.strip()
        if not out:
            raise DownloaderError("cli_error", proc.stderr.strip() or f"exit {proc.returncode}")
        data = json.loads(out.splitlines()[-1])
        if isinstance(data, dict) and data.get("error"):
            err = data["error"]
            raise DownloaderError(err.get("code", "cli_error"), err.get("message", "unknown error"))
        return data

    # ── High-level v1 API (GUI HTTP RPC first, CLI fallback) ───────────────

    def inspect_url(
        self,
        url: str,
        *,
        site_profile_id: str | None = None,
        engine_override: str | None = None,
        force_generic: bool = False,
        fetch_metadata: bool = True,
    ) -> dict[str, Any]:
        if self.is_gui_rpc_running():
            return self.rpc_call(
                "inspect_url",
                {
                    "v": PROTOCOL_VERSION,
                    "url": url,
                    "site_profile_id": site_profile_id,
                    "engine_override": engine_override,
                    "force_generic": force_generic,
                    "fetch_metadata": fetch_metadata,
                },
            )
        args = ["inspect", url]
        if site_profile_id:
            args += ["--profile", site_profile_id]
        if engine_override:
            args += ["--engine", engine_override]
        if force_generic:
            args.append("--force-generic")
        if not fetch_metadata:
            args.append("--offline")
        return self._cli_json(args)

    def enqueue_download(
        self,
        urls: str | list[str],
        *,
        site_profile_id: str | None = None,
        engine_override: str | None = None,
        quality_preset: str | None = None,
        preferred_codec: str | None = None,
        ffmpeg_preset: str | None = None,
        output_dir: str | None = None,
        force_generic: bool = False,
        ignore_archive: bool = False,
    ) -> dict[str, Any]:
        """Enqueues URL(s) via GUI HTTP RPC (live UI registration)."""
        url_list = [urls] if isinstance(urls, str) else list(urls)
        return self.rpc_call(
            "enqueue_download",
            {
                "v": PROTOCOL_VERSION,
                "urls": url_list,
                "site_profile_id": site_profile_id,
                "engine_override": engine_override,
                "quality_preset": quality_preset,
                "preferred_codec": preferred_codec,
                "ffmpeg_preset": ffmpeg_preset,
                "output_dir": output_dir,
                "force_generic": force_generic,
                "ignore_archive": ignore_archive,
            },
        )

    def download_stream(
        self,
        urls: str | list[str],
        *,
        quality: str | None = None,
        codec: str | None = None,
        engine: str | None = None,
        output_dir: str | None = None,
        ignore_archive: bool = False,
        headless: bool = False,
    ) -> Iterator[dict[str, Any]]:
        """Runs `media-crawler-cli.exe download --json` and yields v1 NDJSON CoreEvent dicts."""
        url_list = [urls] if isinstance(urls, str) else list(urls)
        cmd = [str(self.cli_path), "--app-data", str(self.app_data_dir), "--json"]
        if headless:
            cmd.append("--headless")
        cmd += ["download", *url_list]
        if quality:
            cmd += ["--quality", quality]
        if codec:
            cmd += ["--codec", codec]
        if engine:
            cmd += ["--engine", engine]
        if output_dir:
            cmd += ["--output-dir", output_dir]
        if ignore_archive:
            cmd.append("--ignore-archive")

        proc = subprocess.Popen(
            cmd,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            encoding="utf-8",
            errors="replace",
        )
        assert proc.stdout is not None
        for line in proc.stdout:
            line = line.strip()
            if not line:
                continue
            try:
                yield json.loads(line)
            except json.JSONDecodeError:
                continue
        proc.wait()

    def list_jobs(self, *, status: str | None = None, limit: int = 50) -> dict[str, Any]:
        if self.is_gui_rpc_running():
            return self.rpc_call(
                "list_jobs",
                {"v": PROTOCOL_VERSION, "status": status, "limit": limit},
            )
        args = ["jobs", "list", "--limit", str(limit)]
        if status:
            args += ["--status", status]
        return self._cli_json(args)

    def get_job_status(self, job_id: str) -> dict[str, Any]:
        if self.is_gui_rpc_running():
            return self.rpc_call("get_job_status", {"job_id": job_id})
        return self._cli_json(["jobs", "status", job_id])

    def get_job_logs(self, job_id: str) -> dict[str, Any]:
        if self.is_gui_rpc_running():
            return self.rpc_call("get_job_logs", {"job_id": job_id})
        return self._cli_json(["jobs", "logs", job_id])

    def control_job(self, job_id: str, action: str) -> dict[str, Any]:
        if self.is_gui_rpc_running():
            return self.rpc_call(
                "control_job",
                {"v": PROTOCOL_VERSION, "job_id": job_id, "action": action},
            )
        return self._cli_json(["jobs", "control", job_id, action])

    def list_site_profiles(self) -> list[dict[str, Any]]:
        if self.is_gui_rpc_running():
            return self.rpc_call("site_profiles.list", {})
        res = self._cli_json(["profiles", "list"])
        return res.get("profiles", [])

    def upsert_site_profile(self, profile: dict[str, Any]) -> dict[str, Any]:
        if self.is_gui_rpc_running():
            return self.rpc_call("site_profiles.upsert", profile)
        import tempfile

        with tempfile.NamedTemporaryFile("w", suffix=".json", encoding="utf-8", delete=False) as tmp:
            json.dump(profile, tmp, ensure_ascii=False, indent=2)
            tmp_path = Path(tmp.name)
        try:
            return self._cli_json(["profiles", "upsert", str(tmp_path)])
        finally:
            tmp_path.unlink(missing_ok=True)

    def list_cookie_profiles(self) -> list[dict[str, Any]]:
        """Returns cookie metadata only (ID, domains, expiry, status; never raw values)."""
        if self.is_gui_rpc_running():
            return self.rpc_call("cookies.list", {})
        res = self._cli_json(["cookies", "list"])
        return res.get("cookies", [])


def _demo_cli() -> int:
    parser = argparse.ArgumentParser(description="Flumebox Python Client Demo")
    parser.add_argument("--app-data", default="./app_data", help="Path to app_data directory")
    sub = parser.add_subparsers(dest="cmd", required=True)

    sub.add_parser("status", help="Check whether live GUI RPC server is reachable")

    p_inspect = sub.add_parser("inspect", help="Inspect a URL")
    p_inspect.add_argument("url")
    p_inspect.add_argument("--offline", action="store_true")

    p_dl = sub.add_parser("download", help="Download a URL and stream v1 NDJSON events")
    p_dl.add_argument("url")
    p_dl.add_argument("--quality", default=None)

    sub.add_parser("jobs", help="List recent jobs")
    sub.add_parser("profiles", help="List site profiles")

    ns = parser.parse_args()
    client = CommonDownloaderClient(app_data_dir=ns.app_data)

    if ns.cmd == "status":
        print(json.dumps({"gui_rpc_running": client.is_gui_rpc_running()}, indent=2))
    elif ns.cmd == "inspect":
        res = client.inspect_url(ns.url, fetch_metadata=not ns.offline)
        print(json.dumps(res, ensure_ascii=False, indent=2))
    elif ns.cmd == "download":
        for evt in client.download_stream(ns.url, quality=ns.quality):
            print(json.dumps(evt, ensure_ascii=False))
    elif ns.cmd == "jobs":
        print(json.dumps(client.list_jobs(limit=20), ensure_ascii=False, indent=2))
    elif ns.cmd == "profiles":
        print(json.dumps(client.list_site_profiles(), ensure_ascii=False, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(_demo_cli())
