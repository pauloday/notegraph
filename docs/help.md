# notegraph help

What the mouse and keys do. Remap any command key in Settings: click its
`keys.*` line and press the new chord.

## Keys anywhere

{{command-keys}}

Log note shortcuts (an executable log note's "add shortcut" link) run
their note after the command keys above; scripts run with your own
permissions.

## Mouse

| Name | Shortcut | Description |
| ---- | -------- | ----------- |
| Menu | Right-click | The menu for what is under the pointer; type in it to find any command. |
| Link paragraph | Click the gutter | Click the gutter beside a paragraph to link it to a note; click a section to expand it, double-click it to open its note; its header's pin link keeps it open. |
| Open note | Double-click | Double-click a note anywhere to open it in the main panel or map. |
| Pan the map | Middle-drag | Middle-drag in the editor to pan the map from where the note is. |

## Menus

| Name | Shortcut | Description |
| ---- | -------- | ----------- |
| Find a command | Type | Type to find a command, Up/Down or Ctrl+J/K and Left or Ctrl+H to choose, Enter to run, Esc to clear or close. Dialogs (pickers, the checklist, the switcher) take Ctrl+H/J as left/down too. |

## Editor keys

| Name | Shortcut | Description |
| ---- | -------- | ----------- |
| Move between panels | Ctrl+H/J/K/L | H/L left/right (main note, section), J/K down/up the sections. |
| Clipboard and save | Ctrl+C X V A S | Copy, cut, paste, select all, save. |
| Undo / redo | Ctrl+Z / Ctrl+Y | Undo / redo; Esc closes a section or leaves. |
| Checkbox | Ctrl+Enter | Tick or clear a checkbox (- [ ] task), or make the paragraph a task; with a selection over several paragraphs, make each of them a task. |
| Nest list items | Tab / Shift+Tab | In a list item (or a selection of them), nest it a level deeper / shallower; bullets are drawn •, –, → by depth. In a table, move between cells. |
| Sort checkboxes | Ctrl+Shift+Enter | Sort the list of checkboxes around the cursor, completed (- [x]) last; again, completed first. |
| Paragraph to note | Ctrl+D / Ctrl+Shift+D | The paragraph as its own note (linked / unlinked). |
| Title completion | Tab / Up, Down / Enter | While typing a title, other notes' titles holding what is typed show below it: Tab fills in the first (or chosen), Up/Down or a click choose, Enter fills in a chosen one. Enter on a title another note has opens that note (a title-only note's links move to it); titles are unique within a file. |
| Scratch note | `scratch` | A new note in the scratch pad, stamped with the time and linked to this note (in insert mode, this paragraph); Esc goes back, dropping it if nothing was typed. "Show scratch pad" in the menu shows the scratch pad on the map, to drag its notes into place. |
| New linked note | `new_linked_note` | A new blank note linked to the current paragraph, open in the side panel to type into. |
| Checklist | `checklist` | Every checkbox in every note; Space ticks or clears the highlighted one, Enter opens its note at that paragraph, Esc closes. |
| Log note input | +Log, click input file: | Log notes (+Log): click input file: (or Enter on it) to pick the file it reads, (n) session: to pick a session. |
| File note | +File | File notes (+File): edit a file that already exists; input file: picks it. |

## Vim keys

Vim keys need `vim: true` in Settings; the cursor is a block, a bar
inserting, a highlight selecting.

| Name | Shortcut | Description |
| ---- | -------- | ----------- |
| Move | h j k l, w b e, 0 ^ $, gg G | Move, with a count before (3w). |
| Insert | i a I A o O | Insert; Esc back to normal. |
| Edit | x X, D C s, r, p P, u | Delete, change, replace, put, undo (Ctrl+Y redoes). |
| Whole paragraphs | d c y + motion, dd cc yy | On whole paragraphs (3dd). |
| Visual | v + motion, then y d c | Select, copy, delete or change. |
| Search | /text ?text, n N | Search forward or back and repeat; . is any character, * repeats, ^ $ anchor, \ escapes; a capital makes it match case. |

## Settings

| Name | Setting | Description |
| ---- | ------- | ----------- |
| Border style | right-click menu | The border style of a note or group (rounded, square or chamfer), from its right-click menu. The editor's panels and scrollbars follow the open note's; menus and dialogs are always square. |

## Map

| Name | Shortcut | Description |
| ---- | -------- | ----------- |
| Pan | Drag | Drag to pan (free through empty space while you hold; releasing snaps back to a note). |
| Zoom | Wheel, Ctrl+=/Ctrl+- | Wheel or Ctrl+=/Ctrl+- to zoom; below 42.5% the overview (drag a note to move it), below 15% the group overview, below 10% the canvas overview (drag a group or its note to move the group, elsewhere to move the canvas: onto another's middle to swap, left or right to go beside it, top or bottom to go above or below). Linked canvases sit round this one; drag a note across a border to move it into that file. |
| Type into | Click | Click text or a link's label to type into it, a shared curve to cycle its links; Esc steps back out of the map. |
| Select neighbour | Arrows | Arrows: select the next note that way; Shift+arrows pan; Enter types into the selected note. |
| Hide links | Right-click the map, "Hide links" | Hide every link but the selected note's, so only its links show as you select notes. "Show links" shows them all again. |
| Focus on a note | Long-click a note | Hold a click on a note for half a second to hide every note not linked to it (in any canvas); the note stays selected, without its dashed frame. Click empty space to show every note again, the note still selected. |
| Multi-select | Shift-click, Shift-drag | Shift-click a note to add or remove it from the selection; Shift-drag from empty space selects a rubber-band area; `select_group` (Ctrl+Alt+G) selects every note in the group under the pointer; Esc clears the selection. Selected notes are dashed; dragging or deleting acts on them all. |
| Note menu | Right-click a note | Right-click a note to color, pin (it stays put on screen) or delete it, or resize it: "Resize" makes the note itself grow/shrink from its corner as the pointer moves (snapped to 10 units, regular size within 20, never below half of it) — click sets it and saves, Esc cancels, and "Reset" beside it (once resized) returns it to the regular size; a group to color, name, give a background, set its kind (freeform, row, column, stack), resize it ("Resize group": the box keeps its top left cell and reaches to the cell under the pointer; click sets it, the notes in the new box being the group's, Esc or right-click cancels) or delete it; the background for +Note (under the pointer), +Group (overview), sizes and backgrounds. |
| Group label | Click it | A group's name sits on its border: click it to type a new one, Enter or Esc when done. Its kind sets how its notes sit in the box (a row across the top, a column down the left, a stack piled at the top left) and its border's style. |

## Map vim keys

| Name | Shortcut | Description |
| ---- | -------- | ----------- |
| Select note | h j k l | Select the note that way; H J K L pan; w b, gg G: next / previous, first / last note. |
| Linked notes | ] [ | Round the notes linked to the selected one. |
| Centre and zoom | zz, + -, zo | zz centre; + - zoom; zo overview or full size. |
| Find note | /text ?text, n N | Find a note by title as you type, and again. |
| Edit | Enter, i a, gd, o | Enter: edit in normal mode; i a: insert; gd: open in the editor; o: new note under the pointer. |
| Move on grid | m then h j k l | Move the note on the grid (Enter when done); u (or Ctrl+Z) undo a move at this zoom. |
| Pin, delete, palette | gp, dd, : | gp pin; dd delete (the selection, when there is one); : palette. |
