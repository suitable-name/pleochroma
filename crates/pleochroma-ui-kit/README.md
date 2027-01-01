# pleochroma-ui-kit

The shared Slint UI kit of the Pleochroma apps (Pleochroma Cut, the coordinator, the Android app).

- `ui/theme.slint`: the `Theme` tokens.
- `ui/shared/`: `PleoPalette`, `PleoFigures`, `PleoGlass`, `PleoRigThumb`, `DiagramMath` (the zoom
  and pan arithmetic of the Diagram views) and `TooltipText`, the wrapped text every tooltip of the
  desktop, the browser and the coordinator holds.
- `ui/components/kit/` holds the shared widgets and `keyboard.slint`, which gives each window a
  keyboard model and a surface to recover lost focus. `kit.slint` re-exports them.
- `ui/components/kit/popup_place.slint` holds `PopupPlace`, where every popup menu asks for its
  place and height, and `overflow.slint` holds `OverflowRow`, how many entries of a row fit beside
  a button that lists them all.
- With the feature `rows` the crate also holds the helpers that bring a Slint list up to date, and
  with the feature `keyboard` the reader of what holds the keyboard in a window.

An app build script registers the folder as the library `pleochroma-kit`:

```rust
slint_build::CompilerConfiguration::new().with_library_paths(pleochroma_ui_kit::library_paths())
```

and its `.slint` files import `@pleochroma-kit/theme.slint`, `@pleochroma-kit/components/kit/kit.slint` and so on.
Pleochroma Cut keeps stub files at the old `apps/pleochroma-cut/ui/...` paths that re-export from the library.
