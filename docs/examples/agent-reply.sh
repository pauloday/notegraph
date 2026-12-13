#!/usr/bin/env bash
# The agent's reply to "make a plan", for a file holding one note,
# "Kitchen renovation". Running it turns that file into
# agent-reply.canvas, but for layout and for coloring only the reply
# yellow. See docs/AGENT_NOTES.md, section 7.
#
# Run it with: bash agent-reply.sh path/to/kitchen.canvas
set -euo pipefail
F="${1:?usage: $0 FILE.canvas}"
ng() { notegraph "$@"; }

# The question the plan waits on, tagged as open and tied to the
# user's flooring paragraph.
ng note add "$F" --id floor-q --title "Flooring: tile or vinyl?" \
  --near "Kitchen renovation" \
  --para "Tile lasts longer and suits a wet kitchen, but costs about twice as much fitted." \
  --para "Vinyl is cheaper and warmer underfoot; good sheet vinyl lasts 15-20 years."
ng link "$F" --from floor-q --to "Kitchen renovation" --to-para 3 --label expands
ng tag "$F" "Open questions" floor-q

# The plan: a hub with one paragraph per step...
ng note add "$F" --id plan --title "Renovation plan" --near floor-q --stdin <<'EOF'
Four steps, in order. Each links to its own note, and each step links to the next.
1. Measure and sketch the layout
2. Get three quotes
3. Choose the flooring
4. Book the work
EOF

# ...a note per step, each linked from its paragraph of the hub...
ng note add "$F" --id step-1 --title "Measure and sketch the layout" --near plan \
  --para "Mark where a longer counter or an island could go: the counter space you asked for decides the layout."
ng note add "$F" --id step-2 --title "Get three quotes" --near step-1 \
  --para "Send each contractor the sketch and ask for an itemised quote within the budget."
ng note add "$F" --id step-3 --title "Choose the flooring" --near step-2 \
  --para "Waits on the flooring question."
ng note add "$F" --id step-4 --title "Book the work" --near step-3 \
  --para "Book the contractor whose quote fits, flooring included."
for n in 1 2 3 4; do
  ng link "$F" --from plan --from-para "$n" --to "step-$n"
done

# ...chained in order, and tied to what they build on.
ng link "$F" --from step-1 --to step-2 --label then
ng link "$F" --from step-2 --to step-3 --label then
ng link "$F" --from step-3 --to step-4 --label then
ng link "$F" --from step-1 --from-para 0 --to "Kitchen renovation" --to-para 1 --label for
ng link "$F" --from step-2 --from-para 0 --to "Kitchen renovation" --to-para 0 --label within
ng link "$F" --from step-3 --from-para 0 --to floor-q --label "blocked by"

# Laid out together and placed in the nearest free space.
ng group add "$F" --label "Renovation plan" --color 5 plan step-1 step-2 step-3 step-4

# The reply: the outcome first, then what to look at.
ng note add "$F" --id reply-1 --title "Reply: a plan for the kitchen" --color 3 \
  --near "Kitchen renovation" --open \
  --para "A four-step plan from your notes. Step 3 waits on one choice from you." \
  --para "The plan" \
  --para "Tile or vinyl for the floor?"
ng link "$F" --from reply-1 --from-para 1 --to plan
ng link "$F" --from reply-1 --from-para 2 --to floor-q
