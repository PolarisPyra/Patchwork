"""Measure the first frame and the populated one with an isolated home on Linux.

"first" and "workspace" measure GPU submissions from main. "launch" measures
from before process creation to receipt of the first post-present report,
including loader and reporting overhead. Times are in ms and exclude scanout.

Run with uv run --no-project scripts/measure-startup.py after a desktop release
build. An optional database must be a self-contained, sanitized test snapshot.
The app can run scheduled jobs, resume chats and access paths in that snapshot.
"""

import argparse
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import tempfile
import threading
import time


def measure(binary, snapshot, cache, *, prime_pipelines=False, record_order=False):
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as tmp:
        home = Path(tmp)
        if snapshot:
            data = home / "data/patchwork"
            data.mkdir(parents=True)
            shutil.copyfile(snapshot, data / "patchwork.db")
        env = dict(
            os.environ,
            HOME=tmp,
            XDG_DATA_HOME=str(home / "data"),
            XDG_CONFIG_HOME=str(home / "config"),
            XDG_STATE_HOME=str(home / "state"),
            XDG_CACHE_HOME=cache,
            PATCHWORK_BOOT_TRACE="1",
        )
        started = time.perf_counter_ns()
        launch = None
        with subprocess.Popen(
            [binary], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE
        ) as app:
            watchdog = threading.Timer(30, app.kill)
            watchdog.start()
            try:
                if record_order:
                    from startup_order import sample_code_pages
                    pages = sample_code_pages(app, binary)
                for line in app.stderr:
                    if not line.startswith(b"patchwork-boot "):
                        continue
                    if launch is None:
                        launch = (time.perf_counter_ns() - started) / 1_000_000
                    print(line.decode().strip(), flush=True)
                    values = dict(token.split(b"=") for token in line.split()[1:])
                    if b"WorkspaceSubmit" in values:
                        if record_order:
                            from startup_order import write_order
                            write_order(binary, pages)
                            return
                        if prime_pipelines:
                            # The renderer publishes its file atomically after presentation.
                            deadline = time.monotonic() + 5
                            folder = Path(cache) / "patchwork-gpu"
                            while not any(folder.glob("wgpu_pipeline_cache_vulkan_*")):
                                if time.monotonic() >= deadline or app.poll() is not None:
                                    raise RuntimeError("Vulkan pipeline cache was not saved")
                                time.sleep(0.01)
                        return (
                            launch,
                            int(values[b"Submit"]) / 1000,
                            int(values[b"WorkspaceSubmit"]) / 1000,
                        )
                raise RuntimeError(
                    f"Process exited with status {app.wait()} before workspace submission"
                )
            finally:
                watchdog.cancel()
                app.kill()
                app.wait()
                # Let short-lived CLI discovery helpers exit before removing HOME.
                time.sleep(0.6)


def cold_launch(binary, snapshot, cache, *, record_order=False):
    # /tmp is often tmpfs. Keep only the disposable executable on disk.
    target = Path(__file__).resolve().parents[1] / "target"
    target.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=target) as folder:
        copy = Path(folder) / "patchwork"
        shutil.copyfile(binary, copy)
        copy.chmod(0o700)
        with copy.open("rb") as file:
            os.fsync(file.fileno())
            os.posix_fadvise(file.fileno(), 0, 0, os.POSIX_FADV_DONTNEED)
        pages = int(subprocess.check_output(
            ["fincore", "--noheadings", "--raw", "--output", "PAGES", copy],
            text=True,
        ))
        if pages:
            raise RuntimeError(
                f"Cold launch invalid: {pages} executable pages still resident. "
                "Use a disk-backed target directory."
            )
        print("Verified 0 resident executable pages", flush=True)
        return measure(copy, snapshot, cache, record_order=record_order)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", default="target/release/patchwork")
    parser.add_argument("--snapshot", type=Path)
    parser.add_argument(
        "--record-order", action="store_true",
        help="Profile one isolated Linux launch to target/startup.order instead of timing it",
    )
    parser.add_argument(
        "--cold-copy", action="store_true",
        help="Verify zero resident pages on a private executable copy using fincore",
    )
    parser.add_argument(
        "--wayland-ready", action="store_true",
        help="Wait for a Wayland round trip before timing a newly started compositor session",
    )
    args = parser.parse_args()
    if args.record_order and args.snapshot:
        parser.error("Record the code layout with an empty database")
    if args.wayland_ready:
        # A socket may already exist while the compositor is still initializing.
        subprocess.run(
            ["wayland-info"], check=True, timeout=10, stdout=subprocess.DEVNULL
        )
    pipelines = os.getenv("PATCHWORK_PIPELINE_CACHE") == "1"
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as tmp:
        binary = Path(args.binary).resolve(strict=True)
        if args.record_order:
            cold_launch(binary, None, Path(tmp) / "profile", record_order=True)
            return
        shared = Path(tmp) / "shared"
        cases = [("fresh", 3)]
        if pipelines:
            cases.append(("restored-pipelines", 3))
        cases.append(("reused", 5))
        for index, (label, count) in enumerate(cases):
            runs = []
            if index == 1:
                measure(binary, args.snapshot, shared, prime_pipelines=pipelines)
            for i in range(count):
                cache = shared if label == "reused" else Path(tmp) / f"{label}-{i}"
                if label == "restored-pipelines":
                    shutil.copytree(shared / "patchwork-gpu", cache / "patchwork-gpu")
                launch_fn = cold_launch if args.cold_copy and label != "reused" else measure
                runs.append(launch_fn(binary, args.snapshot, str(cache)))
            launch, first, workspace = map(statistics.median, zip(*runs))
            print(
                f"{label} median in ms, launch {launch:.3f}, "
                f"first {first:.3f}, workspace {workspace:.3f}"
            )


if __name__ == "__main__":
    main()
