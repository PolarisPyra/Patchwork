"""Linux ELF startup ordering for the release benchmark's own child process."""

import mmap
from pathlib import Path
import select
import subprocess
import sys
import time


def sample_code_pages(app, binary):
    """Track the present bit of the executable mapping until the first frame report."""
    proc = Path("/proc") / str(app.pid)
    for line in (proc / "maps").read_text().splitlines():
        fields = line.split(maxsplit=5)
        if len(fields) == 6 and fields[1] == "r-xp" and fields[5] == str(binary):
            break
    else:
        raise RuntimeError("No executable mapping for the release binary")
    start, end = (int(v, 16) for v in fields[0].split("-"))
    page = mmap.PAGESIZE
    first = int(fields[2], 16) // page
    # Each native-endian pagemap entry is 64 bits. Use only bit 63.
    high = 7 if sys.byteorder == "little" else 0
    samples = []
    with (proc / "pagemap").open("rb", buffering=0) as pagemap:
        deadline = time.monotonic() + 1
        while time.monotonic() < deadline:
            pagemap.seek(start // page * 8)
            entries = pagemap.read((end - start) // page * 8)
            samples.append(entries[high::8])
            if select.select([app.stderr], [], [], 0.001)[0]:
                break

    order = {}
    for tick, entries in enumerate(samples):
        for index, flags in enumerate(entries, first):
            if flags & 128:
                order.setdefault(index, tick)
    return order


def write_order(binary, pages):
    """Convert file pages to text symbols, accounting for ELF segment alignment."""
    headers = subprocess.check_output(["readelf", "-lW", binary], text=True)
    loads = [line.split() for line in headers.splitlines() if " LOAD " in line and " E " in line]
    if len(loads) != 1:
        raise RuntimeError("Expected a single executable ELF segment")
    bias = int(loads[0][2], 16) - int(loads[0][1], 16)
    symbols = []
    listing = subprocess.check_output(["nm", "-an", binary], text=True)
    for line in listing.splitlines():
        fields = line.split()
        if len(fields) != 3 or fields[1] not in ("t", "T"):
            continue
        address = int(fields[0], 16)
        tick = pages.get((address - bias) // mmap.PAGESIZE)
        if tick is not None:
            symbols.append((tick, address, fields[2]))
    if not symbols:
        raise RuntimeError("No startup symbols found. Use a release with its symbol table.")
    names = dict.fromkeys(name for _, _, name in sorted(symbols))
    output = Path(__file__).resolve().parents[1] / "target" / "startup.order"
    output.write_text("".join(f"{name}\n" for name in names))
    print(f"Recorded {len(names)} symbols in {output}")
