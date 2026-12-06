#!/usr/bin/env bash
# SPDX-License-Identifier: FSL-1.1-MIT
# R6 (draft/rig-plan.md): 10 phrases rendered with macOS `say` to 16 kHz mono WAV, scored by the existing STT bench
# (stt_bench.rs; it writes WER numbers, never transcripts of private data). WAVs are deleted at the end.
# Usage: scripts/rig/speech.sh <bench dir with models/>   (SO_BENCH_DIR layout, see stt_bench.rs)
# Result: <bench dir>/results.md written by the bench. Needs macOS (say), node, cargo.
set -euo pipefail
BENCH=${1:?usage: speech.sh <bench dir with models/>}
REPO=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
[ -d "$BENCH/models" ] || { echo "speech: $BENCH/models missing (put the .gguf model there)" >&2; exit 2; }
for t in say node cargo; do command -v "$t" >/dev/null || { echo "speech: missing tool: $t" >&2; exit 2; }; done

# Phrases come from the step-6 suite: the first 10 distinct ones (single source of truth).
PHRASES=()
while IFS= read -r line; do PHRASES+=("$line"); done < <(node -e '
const s = require(process.argv[1]); const seen = new Set();
for (const r of s.rows) { if (r.tag !== "AUTO") continue;
  for (const p of [...(r.phrase ? [r.phrase] : []), ...(r.phrases ?? []), ...(r.perPhrase ?? []).map((x) => x.phrase)]) seen.add(p); }
console.log([...seen].slice(0, 10).join("\n"));' "$REPO/scripts/rig/suites/step6.json")
[ "${#PHRASES[@]}" -eq 10 ] || { echo "speech: expected 10 phrases, got ${#PHRASES[@]}" >&2; exit 1; }

WORK=$(mktemp -d)                          # our own scratch dir
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$WORK/us"
: > "$WORK/us/refs.tsv"
i=0
for p in "${PHRASES[@]}"; do
  i=$((i + 1)); f=$(printf 'rig-%02d.wav' "$i")
  say -o "$WORK/us/$f" --data-format=LEI16@16000 -- "$p"
  printf '%s\t%s\n' "$f" "$p" >> "$WORK/us/refs.tsv"
done
ln -s "$BENCH/models" "$WORK/models"

cd "$REPO/desktop/src-tauri"
cargo build --release
SO_BENCH_DIR="$WORK" cargo test --release --lib stt_bench -- --ignored --nocapture --test-threads=1
cp "$WORK/results.md" "$BENCH/rig-speech-results.md" 2>/dev/null || true
echo "speech: done; WAVs deleted; results in $BENCH/rig-speech-results.md"
