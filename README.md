# SnagShot

A pure-Rust, Windows-first screenshot capture, screen recorder, non-destructive image editor, simple video editor, and media library manager inspired by Flameshot and Snagit.

## Features

### Image Capture
- **Region Capture Overlay**: Fullscreen frozen-screen selector with dimmed backdrop, crosshair guides, live pixel dimensions HUD, and instant floating action bar (Edit, Copy, Save PNG, Cancel).
- **Window-Snap Detection**: Hover over any visible window during capture to highlight its bounds and click once to snap to that window.
- **Magnifier Loupe**: Zoomed 11x11 pixel loupe next to the cursor with center pixel crosshair, coordinates, and live HEX color readout.
- **Fullscreen, Multi-Monitor, and Delayed Capture**: Instant full desktop capture or 3-second countdown delay.
- **Scrolling Capture**: Multi-frame vertical stitching using row overlap matching.
- **Native 16-bit Windows HDR Capture**: Uses DXGI Desktop Duplication (`DXGI_FORMAT_R16G16B16A16_FLOAT`) with Windows SDR white-level scaling and soft highlight tone mapping so HDR displays never look burned out.

### Non-Destructive Image Editor
- **Layered Document Model**: Base image and editable vector/effect annotations are stored separately so captures can always be reopened and re-edited.
- **18 Tools with Vector Icons and Shortcuts**:
  - `V`: Select (move, resize handles, z-order Forward/Back, duplicate, delete)
  - `H`: Hand / Pan (also available anytime via `Space + Drag` or middle-mouse drag)
  - `A`: Arrow (solid, dashed, dotted, single or double-headed)
  - `L`: Line (solid, dashed, dotted)
  - `R`: Rectangle (configurable fill and corner radius)
  - `E`: Ellipse
  - `Q`: Callout (speech bubble with draggable tail and inline text editing)
  - `T`: Text (live on-canvas inline editing by double-clicking)
  - `S`: Step Badge (auto-incrementing numbered circles)
  - `M`: Highlighter
  - `P`: Freehand Pen
  - `B`: Blur (non-destructive Gaussian blur region)
  - `X`: Pixelate (mosaic redaction region)
  - `O`: Spotlight (dims outside the selected region)
  - `K`: Stamp (Check, Cross, Warning, Info, Star, Cursor)
  - `U`: Cut Out (horizontal or vertical slice-and-stitch with jagged seam)
  - `F`: Magic Fill / Eraser (content-aware border-interpolated background fill)
  - `C`: Crop
- **Quick Styles & Full Property Inspector**: Edit color, fill, line width, line style, corner radius, font size, opacity, blur sigma, pixel block size, step number, and stamp type on any selected annotation.
- **Canvas & Image Effects**: Auto-expanding canvas, Border, Drop Shadow, Grayscale, Invert, Brightness, Contrast, and Canvas Resize.
- **Grab Text (OCR)**: Native Windows WinRT OCR (`Windows.Media.Ocr`) with clipboard copy and full-text Library search indexing.
- **Undo / Redo & Recent Captures Filmstrip**: Full history (`Ctrl+Z` / `Ctrl+Y`) and bottom tray for fast switching.
- **Export & Clipboard**: Copy flattened image (`Ctrl+C`), Paste from clipboard, or export as PNG, JPEG, WebP, or BMP.

### Video Recording & Simple Video Editor
- **Region & Fullscreen Recording**: Smooth GPU-accelerated DXGI HDR capture with a 4096-entry sRGB LUT and parallel JPEG frame encoder thread (15, 24, 30, or 60 FPS).
- **Recording Controls**: Optional 3-2-1 countdown, compact always-on-top control bar (Pause/Resume, Stop & Edit, Cancel), cursor highlight halo, and click ripple animations.
- **Simple Timeline Editor**: Play/Pause (`Space`), frame stepping, loop playback, Trim Start/End, Cut Out multiple middle segments, playback speed control (`0.25x` to `4.0x`), and Send Frame to Image Editor.
- **Zero-Dependency Export**: Hardware-accelerated H.264 MP4 via native Windows Media Foundation (`IMFSinkWriter`) and pure-Rust Animated GIF export.

### Library & Windows Integration
- **Persistent Local Library**: Stores non-destructive image projects and `.snagvid` video clips under `%LOCALAPPDATA%\SnagShot\library` with thumbnails.
- **Search, Filter & Batch Actions**: Search by title, source app, tags, or OCR text; filter by Favorites or Tags; batch export PNGs.
- **Combine Images / Templates**: Select multiple images in the Library to combine Side-by-Side, Stacked Vertically, or in a 2x2 Grid.
- **Windows Taskbar Jump List & System Tray**: Right-click the SnagShot taskbar icon (even when pinned or minimized) to launch Capture Region, Capture Fullscreen, Record Video Region, Record Video Screen, Image Editor, or Library with single-instance command forwarding.
- **Settings**: Customizable global capture hotkey (`Ctrl+Shift+S`, `PrintScreen`, `Alt+Shift+S`, `F9`), default export format, auto-expand canvas toggle, video FPS/cursor/countdown options, and Windows login auto-start.

## Build & Run (Windows)

Requires Rust (1.80+ / MSVC toolchain on Windows 10 or 11).

```powershell
cargo build --release
.\target\release\snagshot.exe
```

Run unit tests:

```powershell
cargo test
```
