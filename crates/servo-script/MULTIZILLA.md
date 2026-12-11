# servo-script 0.9.0, patched

A copy of the `servo-script` 0.9.0 crate from crates.io, used through `[patch.crates-io]` in
`src-tauri/Cargo.toml`. Changes, each marked `MultiZilla:`:

- `dom/html/form_controls/input_type/text_input_widget.rs`, `set_text_run_selection`: an empty
  `<input>` or `<textarea>` handed its selection (the full range of an empty value) on to its
  placeholder, so the placeholder was painted as selected text and no caret showed. The
  placeholder now gets a collapsed range at its start: the caret.
- `dom/html/form_controls/htmlselectelement.rs`, `handle_event`: a focus event other than
  `blur` hid the select's picker, so the click that both focused a select and opened its
  picker had its choice ignored (it took two or three tries). Only `blur` hides it now.

Drop this copy (and the patch entry) when a Servo release fixes it.
