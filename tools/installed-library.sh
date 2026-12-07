#!/usr/bin/env bash
# Render the installed factory library without checkout assets or devices.
set -euo pipefail

if [[ $# -gt 1 || ( $# -eq 1 && $1 != --with-kits ) ]]; then
    echo 'Usage: bash tools/installed-library.sh [--with-kits]' >&2
    exit 2
fi

cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
manifest="$PWD/crates/ff-core/tests/fixtures/factory_voices.tsv"
temp_base=$(cd -- "${TMPDIR:-/tmp}" && pwd -P)
tmp=$(mktemp -d "$temp_base/ff-installed-library.XXXXXXXX")
trap 'rm -rf -- "$tmp"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

cargo install --locked --path crates/ff-cli --root "$tmp/install"

for name in fast-forward ff; do
    if [[ ! -x "$tmp/install/bin/$name" ]]; then
        echo "Cargo did not install the $name executable" >&2
        exit 1
    fi
done

export HOME="$tmp/home" XDG_RUNTIME_DIR="$tmp/runtime"
export XDG_CONFIG_HOME="$HOME/config" XDG_CONFIG_DIRS="$HOME/config"
export XDG_DATA_HOME="$HOME/data" XDG_DATA_DIRS="$HOME/data"
export XDG_CACHE_HOME="$HOME/cache" XDG_STATE_HOME="$HOME/state"
mkdir -m 700 -- "$HOME" "$XDG_RUNTIME_DIR" "$tmp/work"
mkdir -m 700 -- "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_CACHE_HOME" "$XDG_STATE_HOME"
cd -- "$tmp/work"

# Reproduce Omarchy's alias in a child Bash without reading or changing shell settings.
PATH="$tmp/install/bin:$PATH" bash --noprofile --norc -eic '
    alias ff=fzf
    [[ $(type -t ff) == alias ]]
    [[ $(type -P fast-forward) == "$1/fast-forward" ]]
    [[ $(fast-forward --version) == "fast-forward "* ]]
' bash "$tmp/install/bin"

python3 -I - "$tmp/install/bin/fast-forward" "$tmp/install/bin/ff" "$manifest" "${1:-}" <<'PY'
import csv
import json
import math
from pathlib import Path
import shutil
import struct
import subprocess
import sys

program, legacy, manifest, kit_option = sys.argv[1:]


def run(*args, read_json=False):
    result = subprocess.run(
        [program, *args], check=True, text=True,
        stdout=subprocess.PIPE if read_json else subprocess.DEVNULL,
    )
    if read_json:
        return json.loads(result.stdout)


def check_entry_points():
    subprocess.run([legacy, "project", "new", "compat.ffp"], check=True, stdout=subprocess.DEVNULL)
    run("-p", "compat.ffp", "tempo", "set", "101")
    state = ("-p", "compat.ffp", "state", "--json")
    if run(*state, read_json=True)["tempo"] != 101:
        sys.exit("fast-forward did not save the tempo in the project created by ff")
    for status, args in (
        (0, ("--version",)),
        (0, ("--help",)),
        (0, state),
        (1, ("status", "--json")),
    ):
        canonical = subprocess.run([program, *args], capture_output=True)
        alias = subprocess.run([legacy, *args], capture_output=True)
        if canonical.returncode != status or (
            canonical.returncode, canonical.stdout, canonical.stderr
        ) != (alias.returncode, alias.stdout, alias.stderr):
            sys.exit(f"Installed entry points differ or failed for {args}: {canonical}, {alias}")


check_entry_points()


def listed(rows, sound_id):
    matches = [row for row in rows if row["id"] == sound_id]
    if len(matches) != 1:
        sys.exit(f"{sound_id}: expected one catalog entry, got {len(matches)}")
    return matches[0]


def wav_chunks(wav, sound_id):
    if len(wav) < 12 or wav[:4] != b"RIFF" or wav[8:12] != b"WAVE":
        sys.exit(f"{sound_id}: render is not a RIFF WAV")
    if struct.unpack_from("<I", wav, 4)[0] != len(wav) - 8:
        sys.exit(f"{sound_id}: invalid RIFF size")
    chunks = {}
    offset = 12
    while offset + 8 <= len(wav):
        kind, size = struct.unpack_from("<4sI", wav, offset)
        start = offset + 8
        end = start + size
        if kind in (b"fmt ", b"data"):
            if kind in chunks:
                sys.exit(f"{sound_id}: duplicate WAV chunk {kind!r}")
            chunks[kind] = wav[start:end]
        offset = end + size % 2
    if offset != len(wav):
        sys.exit(f"{sound_id}: invalid RIFF chunk size")
    return chunks


def check_wav(path, sound_id):
    # Float PCM preserves NaN and infinity; integer quantization can conceal them.
    chunks = wav_chunks(memoryview(path.read_bytes()), sound_id)
    fmt = chunks.get(b"fmt ", b"")
    if len(fmt) < 16:
        sys.exit(f"{sound_id}: missing WAV format")
    encoding, channels, _, _, frame_size, bits = struct.unpack_from("<HHIIHH", fmt)
    float_guid = bytes.fromhex("03000000 0000 1000 8000 00aa00389b71")
    is_float = encoding == 3 or (encoding == 0xFFFE and fmt[24:40] == float_guid)
    if not is_float or (channels, frame_size, bits) != (2, 8, 32):
        sys.exit(f"{sound_id}: expected stereo 32-bit float PCM")

    pcm = chunks.get(b"data", b"")
    if not pcm or len(pcm) % frame_size:
        sys.exit(f"{sound_id}: PCM is empty or has an incomplete frame")
    energy = 0.0
    for (sample,) in struct.iter_unpack("<f", pcm):
        if not math.isfinite(sample):
            sys.exit(f"{sound_id}: PCM contains a nonfinite sample")
        energy += sample * sample
    if energy / (len(pcm) // 4) < 1e-6:  # −60 dBFS RMS
        sys.exit(f"{sound_id}: PCM is below the audible threshold")


with open(manifest, encoding="utf-8", newline="") as source:
    expected = list(csv.DictReader(source, delimiter="\t"))
if len(expected) != 66 or len({row["name"] for row in expected}) != 66:
    sys.exit("expected manifest must contain 66 distinct factory voices")

run("project", "new", "blank.ffp")
run("-p", "blank.ffp", "tempo", "set", "120")
rows = run("-p", "blank.ffp", "patch", "list", "--json", read_json=True)["patches"]
for voice in expected:
    sound_id = f"factory:{voice['name']}"
    row = listed(rows, sound_id)
    if (row["origin"], row["kind"], row["category"]) != ("factory", "patch", voice["category"]):
        sys.exit(f"{sound_id}: expected factory patch in {voice['category']}, got {row}")

edit = ("-p", "voice.ffp")
wav = Path("voice.wav")
for voice in expected:
    name = voice["name"]
    sound_id = f"factory:{name}"
    shutil.copyfile("blank.ffp", "voice.ffp")
    run(*edit, "track", "patch", "t1", sound_id)
    assigned = run(*edit, "patch", "list", "--search", name, "--json", read_json=True)
    if listed(assigned["patches"], sound_id)["tracks"] != ["t1"]:
        sys.exit(f"{sound_id}: assignment did not survive reopening the project")
    length = "0.25" if voice["category"] == "drum" else "2"
    run(*edit, "note", "add", "t1", voice["pitch"], "0", length, "--vel", "100")
    run(*edit, "render", str(wav), "--bits", "32f", "--tail", "1")
    check_wav(wav, sound_id)
    wav.unlink()

print(f"Installed fast-forward listed, assigned and rendered {len(expected)} factory voices.")

if kit_option == "--with-kits":
    filters = ("--kind", "kit", "--category", "drum", "--origin", "factory")
    kit_rows = run("-p", "blank.ffp", "patch", "list", *filters, "--json", read_json=True)["patches"]
    families = ("studio", "boom", "chip", "velvet", "punch", "dust", "metal", "glass")
    edit = ("-p", "kit.ffp")
    wav = Path("kit.wav")
    for family in families:
        sound_id = f"factory:rack-{family}"
        listed(kit_rows, sound_id)
        shutil.copyfile("blank.ffp", "kit.ffp")
        run(*edit, "track", "patch", "t1", sound_id)
        assigned = run(*edit, "patch", "list", *filters, "--json", read_json=True)
        if listed(assigned["patches"], sound_id)["tracks"] != ["t1"]:
            sys.exit(f"{sound_id}: assignment did not survive reopening the project")
        kit = run(*edit, "kit", "show", sound_id, "--json", read_json=True)
        for step, pad in enumerate(kit["pads"]):
            run(*edit, "note", "add", "t1", str(pad["note"]), str(step / 4), "0.25", "--vel", "100")
        render = (*edit, "render", str(wav), "--bits", "32f", "--tail", "1")
        run(*render)
        check_wav(wav, sound_id)
        first = wav.read_bytes()
        wav.unlink()
        run(*render)
        if wav.read_bytes() != first:
            sys.exit(f"{sound_id}: repeat render differs")
        wav.unlink()
    print(f"Installed fast-forward listed, assigned and rendered {len(families)} factory kits.")
PY
