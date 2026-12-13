#!/usr/bin/env bash
# The agent's second reply in the worked example of docs/AGENT_NOTES.md
# (section 7). Run on agent-input.canvas, it gives agent-reply.canvas,
# but for where `--near` and `group add` place the notes.
#
#   bash agent-reply.sh agent-input.canvas
set -euo pipefail
F="${1:?usage: $0 FILE.canvas}"

# Ask for a profile: a log note whose default contents are a script that
# replaces its own file with the output. Linked to the user's todo item.
notegraph log add "$F" --id profile --title "Profile: 2025 import" \
  --input ./logs/profile.log --near "Speed up CSV import" --executable --defaults-stdin <<'EOF'
# Click Run, or: sh ./logs/profile.log   (replaces this file with the profile)
{
  cd "$(dirname "$0")/.."
  cargo build -q --release
  perf record -q -g -o /tmp/ledger.perf ./target/release/ledger import data/2025.csv
  perf report -i /tmp/ledger.perf --stdio --no-children --percent-limit 2
  exit
} > "$0" 2>&1
EOF
notegraph link "$F" --from profile --to "Speed up CSV import" --to-para 4 --label for

# The explanation, tied to the file it is about and the red notes it
# answers.
notegraph note add "$F" --id cost --title "Date parsing cost" \
  --para "parse_date builds its regex on every call, so every row pays for compiling it." \
  --para "Compiling that pattern costs a couple of hundred microseconds, most of the 0.24 ms a row." \
  --para "That also answers why the time is linear: the cost is per row, not per file."
notegraph link "$F" --from cost --from-para 0 --to "Importer source" --label in
notegraph link "$F" --from cost --from-para 1 --to "Slowest export" --label "measured on"
notegraph link "$F" --from cost --from-para 2 --to "Why is it linear?" --label answers

# The options, purple, and a risk, orange.
notegraph note add "$F" --id fix-q --title "Faster date parsing?" --color 6 --stdin <<'EOF'
Build the regex once, in a static: the smallest change, same behaviour.
Parse YYYY-MM-DD by hand: fastest, but stricter than the regex.
Both: the hand parser first, the regex as a fallback.
EOF
notegraph note add "$F" --id risk --title "Risk: old date formats" --color 2 \
  --para "Exports from before 2022 sometimes write dates as DD/MM/YYYY. A hand parser must still read them."
notegraph link "$F" --from fix-q --to cost --label fixes
notegraph link "$F" --from fix-q --from-para 1 --to risk --label but
notegraph tag "$F" "Open questions" fix-q

# Laid out together, as a column, in the nearest free space.
notegraph group add "$F" --label "Date parsing" --color 6 --kind column cost fix-q risk

# The reply: the answer first, then a paragraph for each thing to look at.
notegraph note add "$F" --id reply-2 --title "Reply 2: probably the date regex" \
  --color 3 --near "Reply 1: tests first" --open --stdin <<'EOF'
Probably the same cause, yes: the regex is a fixed cost on every row, which is exactly what linear growth looks like. One profile run will confirm it.
Why I suspect the regex
Run the profile with Run on its note (or sh ./logs/profile.log).
Ways to fix it, once confirmed
Which way do you prefer?
Orange notes are risks to check before changing the parser.
EOF
notegraph link "$F" --from reply-2 --to "Reply 1: tests first" --label then
notegraph link "$F" --from reply-2 --from-para 0 --to "Why is it linear?"
notegraph link "$F" --from reply-2 --from-para 0 --to "Speed up CSV import" --to-para 2
notegraph link "$F" --from reply-2 --from-para 1 --to cost
notegraph link "$F" --from reply-2 --from-para 2 --to profile
notegraph link "$F" --from reply-2 --from-para 3 --to fix-q
notegraph link "$F" --from reply-2 --from-para 4 --to "Open questions"
notegraph link "$F" --from reply-2 --from-para 5 --to risk

# Both red notes are answered; last turn's green one goes back to plain.
notegraph note color "$F" "Why is it linear?" 4
notegraph note color "$F" "Slowest export" 4
notegraph note color "$F" "Do the tests cover dates?" none
