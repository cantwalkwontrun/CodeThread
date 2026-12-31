<p align="center">
  <img src="assets/CodeThread-banner.svg" width="430" alt="CodeThread">
</p>

# CodeThread

CodeThread turns source code, prose, Git history and execution traces into animated filaments. Edit the scene in the Windows app or render from the command line with the Rust renderer.

![Obsidian Weave at frame 116](assets/Obsidian.png)

## Windows packages and updates

Download the MSI or portable ZIP from [GitHub releases](https://github.com/cantwalkwontrun/CodeThread/releases).

- **Windows x64 MSI** installs CodeThread for your account in `%LOCALAPPDATA%\Programs\CodeThread` and creates a **CodeThread** shortcut in Start and on the desktop. Close CodeThread before upgrading. The v1.3.1 MSI upgrades v0.5.x through v1.3.0 in place. If you have a manually extracted copy in the destination folder, move it elsewhere first. Settings, palettes and recovery files stay in `%LOCALAPPDATA%\CodeThread`. Uninstall through Windows Settings → Apps → Installed apps.
- **Portable ZIP** works without registration. Extract the whole archive into a writable folder. Keep `portable.flag` beside **CodeThread.exe**. Preferences, palettes, editor profiles and optional recovery copies use the adjacent `Data` directory. For an update, extract the next version into a fresh folder and copy your Data directory. Back up scenes and exports before removing the folder. External programs such as Git and FFmpeg still use their own settings.
- **Check for updates** in **Edit → Preferences** or the Windows tray menu checks the latest stable GitHub release. For matching version numbers, CodeThread compares the installed package identifier with the build information in the release checksums. Both the MSI and portable ZIP support replacement builds. Keep `CodeThread-build.txt` beside the executable.
- **Check daily** in the tray menu and **Edit → Preferences → Check for updates daily** control the same preference. It starts off. When enabled, CodeThread checks when due while running, at most once every 24 hours across windows using the same preferences. Missed checks run on the next launch. Updates appear in the editor without restoring a hidden window. The Windows packages are unsigned. The optional VS Code extension and Neovim plug-in are bundled and installed separately.
- **What’s new** shows release highlights and flags newer builds of the same version. Choose **Later** to keep working. CodeThread downloads a package only when requested and compares its size and SHA-256 with the GitHub release metadata. A matching checksum does not authenticate the publisher.
- For an installed copy, choose **Download update**, then **Install and reopen**. Finish any jobs, resolve pending imports and apply or cancel draft edits first. Choose **Save as** or **Keep for restart** for unsaved changes. CodeThread saves a temporary scene and session under `%LOCALAPPDATA%\CodeThread\UpdateSessions`. A Windows PowerShell helper waits for CodeThread to exit, runs Windows Installer and reopens the editor. The session takes priority over normal startup options once, restoring the frame, playback, preview settings and active panel. The temporary files are removed after restoration. If reopening fails, use **Open scene** on the session’s `scene.json`. Live editor connections and undo history are not part of a saved scene. Portable users can choose **Download ZIP**, then **Save ZIP…** to save a verified archive without replacing the running copy.

## Try the director

Open `examples/Director.json` to see a 12-second loop with automated framing, pulse response, camera push and colour keys. To restore the permanent master, choose **Library → Obsidian Weave · Original**. The app embeds the preset and the original shaders. Editing the copy in the project never overwrites that built-in master.

1. **Animate** coordinates camera and geometry with Autopilot. Follow pulses links motion and exposure to activity. Speed ramp redistributes time within the loop without changing its total duration. Smooth take filters recorded camera keys. Soften seam reduces speed at the boundary and smooths camera keys. Verify the result using Output → Render checks and estimates → Check loop, especially for abrupt events.
2. Choose one of 160 animation channels, set a value and add a key. Seek and add another key. Change interpolation, drag a point or edit **Key**, **Key time** and **Key value** with the keyboard. Time runs from 0 to just below 1 in the source loop, before playback reversal. Curves wrap through frame zero. Pin frequently used channels. A keyed camera axis overrides the recorded path on that axis. Animated twist adds a returning winding to keep the filament closed. Resolution, sampling, integer topology and encoder settings remain fixed per render.
3. **Library** supports pinned saved presets and optional recent files with on-demand previews. Pin A, make edits and compare A/B. Alternatively lock the parts to keep, set a seed and generate twelve previews. Source data always stays attached. Choose a preview to edit it or use **+ Queue** with the current queue settings. Save the resulting scene to reproduce the full combination.
4. **Shape → Geometry family, lens and GPU** includes the Obsidian, Hopf, Clifford, Torus, Lissajous, Möbius, Hyperbolic and Custom families. Custom axes combine two adjacent harmonics with editable amplitudes, frequency and phase. Automatic framing fits the weave at 1× before camera zoom. Zoom above 1× for a closer crop in both preview and export. Use aperture and focus for depth of field, shutter angle for motion blur and supersampling for antialiasing. Each pass costs additional rendering time. GPU selection and buffer budgets apply per renderer. Allow space for previews, exports, drivers and other apps.
5. In **Activity → Live sources and history**, review a watched folder or local JSONL trace before following updates. Folder checks run about every three seconds while visible. Git time travel samples up to 16 matched revisions in a local Git folder and interpolates sector summaries without changing the checkout. Function spotlight, dependency geometry and heatmaps use available source and trace data. A static scan cannot determine which calls actually ran.
6. To follow instrumented activity, append complete UTF-8 Chrome trace events to a local file, one object per line. Times and durations are in microseconds. The reader retains up to 4,096 complete lines from the newest 8 MiB. Use the optional status field for error, retry and recovered outcomes. Follow newest can seek to the latest retained pulse. An example follows.

```jsonl
{"name":"verify","ph":"X","tid":1,"ts":0,"dur":500,"status":"error"}
{"name":"verify","ph":"X","tid":1,"ts":800,"dur":140,"status":"retry"}
{"name":"verify","ph":"X","tid":1,"ts":1050,"dur":400,"status":"recovered"}
```

## Starting a shape and importing code

Hover over controls for help. The **Status** button below the timeline opens the complete message, output and preview warnings, and the last saved location. The text beside it shows the latest message or an active warning.

The desktop editor opens paused by default. **Edit → Preferences → Random shape on startup** varies the unlocked shape controls on fresh launches. A successfully reopened scene takes priority. The CLI still starts from the deterministic master. **Library → Obsidian Weave · Original** restores that master in the editor.

You can edit a shape before importing, or import first and then edit it. A fresh random shape keeps its filament and section counts when code arrives. **Shape → Size weave from project** lets the analysis choose those counts instead. The project still influences the folds and activity. Imported content can change the rendered image even when the controls stay the same.

Open **Repository breakdown** in Activity to see included files, parse coverage, functions, links and the revision available for each repository. Selecting a repository highlights its sampled strands in the preview only. Select it again or choose **Clear repository highlight** to return to the full view. The repository picker also accepts GitHub organisation URLs ending in /orgs/OWNER/repositories. **Select filtered** and **Deselect filtered** affect only matching rows.

Live refreshes keep compatible keyframe drafts and do not consume Undo or Redo entries. **Restore previous source** stops following and restores the preceding revision. Saved presets can be unpinned or located again after a move.

## Effects and source labels

Both are off initially. Under **Effects**, select any combination of the 12 looks. For example, combine **Anamorphic** with **VHS** and lower the VHS strength for a hint of tape movement. Select a look again to remove it. **Bypass** temporarily mutes a look and **Restore** brings back its strength. Scenes with bypassed looks use scene format 5. Earlier readers will reject those files. Overlapping effects blend in a fixed order, so the order of your clicks makes no difference. **Mix** controls the whole stack.

Randomisation locks keep values fixed during a roll. Editing or removing a look afterwards recomputes its contributions. **Randomise effects** varies the 15 levels, active look strengths, Mix and Grain hold. The locks exclude settings from this roll and from **Shape → Randomise all**, which includes effects only when enabled. Click a setting’s die to roll it directly, even when locked. Use **Undo** to go back. Randomised levels sit underneath the looks, so you can still layer presets like Prism on top.

Editing one of the 15 individual effects fixes its value across look changes. **Use look values** releases those manual edits. **Clear all** removes the looks and zeros all effect levels while keeping animation keys. Use **Ctrl+E** to bypass the mix or restore it. In **Animate**, keyframe the mix and each effect independently. Bypassing effects preserves their keys. **Grain hold (frames)** sets how long each deterministic grain pattern lasts. The default is one output frame. Dot matrix, rolling scan, tape jitter, signal echo, diffusion, monochrome, split tone and posterisation join the original monitor, lens and film effects. All effects apply to the strands before labels and picture backgrounds are composited.

After importing code, choose **Labels → Add points**. **Highlights** suggests up to eight functions or files using entry points, call counts and complexity. Choose **All** or type a search to include every name. **Select all** and **Deselect all** apply to the current results across pages, independently for functions and files. Click a row to toggle it. Scenes retain up to 4,096 points including unmatched points. The preview and export cycle through groups of eight over one loop. Use fewer points for longer reading time. **Style → Follow animation** moves captions and diagram text with their markers. Inline tags always follow. Expand a point to edit its caption, detail, side or vertical offset, reorder it or remove it. **Style** sets the display, font, colours, marker, leader and pulse. Ubuntu Light and Hack Mono travel with CodeThread. Georgia and Segoe UI depend on local availability. The renderer shapes bidirectional text and selects fallback fonts. Check for missing glyphs using the output proof.

Diagram and caption layouts place labels at the sides. Inline tags sit by their points. Points only hides lettering. A small project may have one strand per function. Larger projects reuse file or sector locations for unsampled functions. **Exact** means the function has a strand. **File** and **Sector** show reduced mappings. **Give dedicated strand** focuses one function and changes the weave. **Group shared markers** draws coincident anchors once. After a refresh, use **Relink** to reconnect an unmatched point while retaining its caption, side and vertical offset. Generated details refresh with the source. A manual detail identical to the previous generated text is treated as automatic. A different project clears the old points. These markers illustrate the mapping and do not establish a runtime call trace.

**Privacy** — Selected captions and details can include source names and line numbers. They are in saved scene data, queue snapshots and recovery copies even if labels are hidden. Use **Save copy without names** to omit source points, unmatched points and custom activity names. The copy still contains structural data, fingerprints and embedded pictures. Existing files and rendered output are unaffected. After reopening, the full symbol browser needs a source reimport. Scenes using look stacks, manual overrides, new effects or their keyframes use format 3 and require CodeThread v0.8.5 or later. Randomised effect bases use format 4 and require v0.9.0 or later. Formats 1–3 still open. Resave earlier randomised scenes with v0.9.0 before editing them on another computer.

## Accessible editing

The window title shows the open scene, unsaved changes, source and activity mode. Undo, Redo and Reset sit at the far left of the top bar. Reset applies to the active inspector section. **File** contains **Open scene**, **Import** and **Save as**. Use **Edit** for Undo, Redo, Find settings, Keyboard shortcuts and Preferences. **View** contains Cinema, Focus preview and Status details. **Window** controls the panel layout and opens the Library and Queue.

Use the column icons on the top bar or under **Window** to switch between the viewer alone, a single combined inspector, and two independent inspectors. **Fit** changes the preview magnification without affecting saved output. Click a section heading to collapse or expand its controls.

On wide windows the left inspector groups Shape, Light, Effects and Labels. The right inspector groups Motion, Animate, Activity and Output. Drag either inside edge to resize it. Below 1,280 logical pixels, both tab rows share one inspector so the centre stays usable. Choose **Window → Use one inspector** to keep this layout at any size. CodeThread remembers your inspector widths and layout preference.

Drag a sidebar divider past its minimum width to snap the sidebar closed. Double-click a divider to close the sidebar or double-click the same window edge to bring it back. Reduced motion skips the slide.

Use the three panel icons in the preview header or open **View** to collapse and restore Design, Timeline and playback, or Animation independently. In the combined inspector, the side controls toggle their respective tab groups. Hiding the bottom panel keeps your individual playback and timeline choices.

**Mouse wheel** — Hover over a slider or editable number and scroll up to increase it or down to decrease it. Hold **Shift** for finer decimal adjustments. Scroll over the timeline to pause and step by frame, or over empty panel space to scroll the panel. Finish typing before using the wheel to edit a value.

**Ctrl+wheel** scales the entire editor in 10 percentage point steps. Use **Ctrl+0** to restore 100% or open **View → Interface zoom**. Interface scaling leaves the camera and exported scene unchanged.

Drag the preview to orbit the camera. Right-drag vertically, Shift-drag, or scroll to zoom. Right-click for history, preview and camera commands. **Reset camera to default** returns to the manual view and retains the recorded path. **Fit preview** only changes the editor magnification.

Use **Record** above the preview to capture camera movement. **Stop and review** plays the result. **Keep take** applies the recording for replay and export. Discarding restores your previous camera. To edit by dragging again, choose **Motion → Camera view → Manual view**. Camera tracks in Animate take priority over manual gestures.

The **Design** and **Animation** menus open individual sections or hide each inspector. On narrow windows they control the two groups of tabs in the shared inspector. Opening a section from the menu or a shortcut brings that inspector back.

Use **Playback** to show or hide the timeline, animation curves, playback controls and status bar. When space allows, the timeline plots the three rotation planes until you add keyframes. It then shows up to three keyed channels at a time. Select another track in **Animate** to see its group. Drag across the curves to seek or select a channel name to edit it. The menu also lets you scrub, step through frames, play, change preview speed, loop and inspect status while those rows are hidden. Job progress stays visible during a render. **Window → Show all panels** restores the workspace without resetting your scene. **Find** takes you to a matching control. Right-click a supported slider and choose **Set keyframe at playhead** to open its channel in **Animate**. **Esc** returns to the original control. A right-click also offers Reset. Press **Alt+Backspace** to reset a focused slider.

In **Animate**, apply or cancel an edited key before moving the playhead. An unfinished key belongs to its original time. During import review, **Undo** discards the preview. If you change the source, import it again or discard the old preview before exporting. The close dialogue lets you choose which scene to save.

Open **Edit → Keyboard shortcuts** or press **F1**. Activate a binding, then press the desired key combination. Escape cancels. Clear an existing binding to reuse its combination or restore the defaults. Tab and Shift+Tab navigate controls. Enter activates a focused button. Keyboard commands yield to text editing. High contrast controls and text, larger interface text, reduced motion and start paused are available in **Edit → Preferences**.

In the unsaved changes dialog, **Cancel** starts focused. Press **Esc** to return to editing, **Tab** or **Shift+Tab** to cycle through enabled actions, or the arrow keys to move. **Enter** and **Space** activate the focused action. **Alt+S** saves the scene or import preview, **Alt+U** saves the current scene when a preview is pending, and **Alt+D** discards unsaved edits immediately. When updating, **Alt+K** keeps a temporary copy for restart instead of offering Discard. Change these bindings under **Edit → Keyboard shortcuts → Unsaved changes dialog**.

| Default | Action |
|---|---|
| Space / Home | Play or pause / stop |
| Left / Right | Step one frame |
| F9 / F11 / Esc | Focus editor / Cinema / leave the active view |
| Ctrl+Z / Ctrl+Y | Undo / redo scene edits |
| Ctrl+F / Ctrl+O / Ctrl+Shift+S | Find settings / open scene / save as |
| Ctrl+E | Toggle effects |
| Ctrl+I / Ctrl+T / Ctrl+L / Ctrl+Q | Import / Animate / Library / Queue |

**Find** includes adaptive preview, supersampled playback and optional suspension when the window loses focus. The preview follows the window size and display scaling, up to 4096 pixels on the long edge and 9.44 megapixels. When paused it renders at double the displayed width and height if that fits the budget. Export resolution stays independent. Preview stops when minimised. Background exports continue. The last 48 scene edits are available for undo. Opening another file clears that history. File writes, editor preferences and external tools are separate. Enable local recovery in **Edit → Preferences** to snapshot changed unsaved scenes every 45 seconds and when the window loses focus or minimises. Recovery saves committed edits while you review an import. Each session keeps up to eight recent snapshots, including embedded pictures. **Library → Recover autosaves → Manage recovery storage** shows the space used and lets you review older copies before confirming deletion. Close older app versions before cleanup. Recovery filenames include the source title. Use **Library → Recover autosaves → Refresh list** to see copies from other windows. Open one in Library and use Save as to keep it.

## Queue and high precision output

Choose **Output → Save as default** to reuse the current dimensions, frame rate, seconds per loop, repeat count, speed, direction and H.264 quality when starting a new scene. Apply any typed frame rate first. **Apply defaults** copies the saved settings into the current scene. **Clear defaults** restores the factory starting settings for future scenes and leaves the current scene alone. Opening or recovering a scene keeps its saved output settings. The background still determines whether movie export uses MP4 or transparent MOV.

**Save PNG** and queued stills use the displayed frame. Gallery stills use the frame shown on each card. An unapplied animation key previews on the canvas. Apply or cancel the key before exporting. **Output → Output detail · 1:1** renders a crop of up to 512 × 320 output pixels at actual size. Change Crop X and Crop Y to inspect different areas. The renderer skips tiles outside the crop while keeping the original projection, lighting margins and label placement.

Use **Library → Generate variations** to compare designs. **Show gallery** and **Animate thumbnails** work independently. Reduced motion keeps the gallery still. Select the thumbnail to apply it, or choose **Export** on the card for a PNG of its displayed frame or a full movie without changing the active scene. **+ Queue** uses the selected queue format. When browsing with a pending import, choose **Use project** or **Discard preview** before generating variations.

**Queue preflight** checks each saved scene and reports its output plan, disk space and available FFmpeg encoders. These are per-job estimates. Free space is shared, and the driver is tested when encoding starts. **Open movie** opens an existing completed movie. **Check loop** considers opacity changes as well as colour.

**Queue** supports Movie, PNG 8, PNG 16 and HDR EXR. Adding a job immediately saves a scene and render plan in its own output folder, including hidden labels and embedded pictures. Removing a queue entry leaves its folder on disk. Expand **Recover saved jobs** and use **Find saved jobs** on a trusted output folder to review up to 128 jobs or **Recover job folder** to reopen a specific job. The initial status uses filenames. The queue verifies frames on start. While the queue is rendering, wait for it to finish or stop it before starting a direct export.

Use **Stop and keep frames** to interrupt a render. Resume checks the scene, fonts and frame checksums. If frames have changed or are incomplete, choose **Rebuild damaged checkpoints** before restarting. Each checkpoint now identifies its job and frame number. CodeThread moves affected files into a separate folder and renders those frames again. Recovery requires the same CodeThread version that created the job. After upgrading, choose **Requeue as new** for a readable older job. This copies its scene and plan to a new folder beside the original and starts from scratch. You can also open its **scene.json** and choose a different plan. Keep the old folder until the replacement render is complete. A changed font environment may require a fresh job. Repeated queued movies reuse one rendered loop. Encoding restarts on recovery. Quick exports use a separate direct path.

NVIDIA, Intel and AMD H.264 options require a compatible GPU, driver and FFmpeg build. CPU encoding uses the scene CRF. OpenEXR stores scene-linear half-float RGBA with premultiplied alpha. PNG 16 uses tone-mapped straight alpha. HDR here refers to the EXR output. The standard MP4 is SDR.

```powershell
.\CodeThread.exe --scene examples/Director.json --check-loop --frame 42 --png16 Frame.png --exr Frame.exr | Out-Host
.\CodeThread.exe --family Clifford --pilot 0.45 --react 0.2 --ramp 0.4 --save Clifford.json | Out-Host
```

## Requirements

You need a Windows x64 system, a Vulkan or Direct3D 12 capable GPU and desktop OpenGL. No Rust install is required. Video needs FFmpeg on PATH with libx264 for MP4 or prores_ks for transparent MOV. Git on PATH enables repositories and history.

## First render

1. **File → Open scene** → `examples/Violet-Angular.json` to try a 12-second, 60 fps scene. Open `Obsidian.json` for the original 36-second, 1,080-frame look. The example `examples/CodeThread-source.json` visualises an earlier snapshot of CodeThread’s source.
2. In **Shape**, choose Rounded, Straight, Angular or Square. The sliders below each preset adjust the path between bends, the sharpness of its turns and the outline of each filament bundle independently. **Twist** is the number of spatial windings around the loop. **Motion → Geometry → Drift** controls undulation.
3. Open **Motion → Geometry** and expand **Plane turns and swings**. **Bundle spin** changes the winding over time. Plane turns add full turns per loop. Swings oscillate through the chosen XW, YZ and ZW angles. Negative counts reverse direction. Zero turns removes continuous rotation in that plane. Set its angle to zero as well to remove the swing. Large angles or volumes may move the weave beyond the frame.
4. Change the palette and background in **Light**. In **Output**, choose dimensions, timing and format. Apply a typed frame rate with **Enter** or **Apply**, or restore the previous rate. Use **Render checks and estimates → Test encode** to check the actual encoder with up to five full-size frames and a rough range for the full render before committing to a long film.
5. **Save PNG** captures the selected frame. **Export MP4** or **Export MOV** starts at frame zero. Use fresh filenames. **Save as** saves the scene with the activity profile, motion, colours and output settings.

**Play** and **Pause** share the mint button. **Space** toggles playback. **Stop** (square) returns to frame zero and stays paused. **Restart** (back to start) rewinds while preserving playback. Drag the timeline to scrub, type a frame number starting at zero, enter seconds or minutes:seconds in the time field, or step with the chevrons or arrow keys. The **Preview 1×** menu changes preview speed from 0.25× to 2× without affecting camera recording or export. The **Loop** checkbox controls preview repetition. Turn it off to stop on the last frame. Use **F11** or double-click the image for a clean fullscreen view. Press **Esc** to return. The inspector, controls and branding stay out of the film. On Windows, minimising hides the window when the tray icon is available. Preview playback and camera recording pause until you return. An export already in progress continues. Click the icon to restore. Right-click to open the scene library, export queue or keyboard shortcuts, check for updates, or exit CodeThread.

**CodeThread opens paused at frame zero by default.** The preview renders immediately. Press Play or Space to animate. To play automatically on future launches, clear **Edit → Preferences → Start paused**. Play, Pause and Stop leave that preference unchanged. Reduced motion always starts paused. The Windows tray menu uses dark colours and respects Windows high contrast. **Edit → Preferences** also lets you enlarge the guidance text or reopen the last scene. Reopening is off by default. Enabling it saves the last scene path under %LOCALAPPDATA%/CodeThread. Unsaved scene changes trigger a prompt before opening a scene or exiting. A failed load leaves your current scene intact. **Save as** writes a versioned scene to a new file. Earlier CodeThread scenes are supported.

## Camera and motion

Open `examples/Motion-Studio.json` to try a 12-second scene that combines a five-key camera path, an automated sweep and geometry automation. Open **Motion → Camera view**. The default view is stationary. **View angle** orbits the projected weave horizontally, **Tilt** moves around it vertically and **Zoom** adjusts framing. The background stays in place.

* **Automate camera** adds a repeating sweep, tilt and zoom. Use **Full turns** for a continuous orbit. Negative turns reverse direction. Open `examples/Camera-Sweep.json` for a 12-second example. Open `examples/Camera-Path.json` to try a five-keyframe path.
* Choose **Rehearse** to practise the move. **Record camera** or **Record new take** starts at frame zero with an optional three-second countdown. Move the sliders until **Stop and review** or the amber return interval at 92%. The last 8% of a full pass closes the path. A preview with at least four frames is required.
* Choose **Keep take**, **Retake** or **Discard**. Escape discards the draft and restores the old path, playhead and playback state. **Undo camera** restores the preceding camera after a reset or replacement. A stationary pass displays a warning.
* Select **Manual view** or **Recorded path**. Automation adds a looping sweep to either base. The green readout gives the combined angle, tilt and zoom. Disable **Automate camera** to see the base alone.
* **Keyframes and easing** allows up to 4,096 keys. Seek, choose **Add key at playhead** and enter the framing. Edit the source frame to move a key within the underlying forward loop. **Go to key** respects reverse playback. Choose smooth, linear or ease-in/out interpolation. Smooth uses a periodic cubic curve with bounded tangents.
* Use **Save as** to keep the take in a scene. Export MP4, transparent MOV, stills or PNG sequences with the same camera settings. Recording captures the slider movements only. There is no screen capture or audio.
* For the geometry itself, try **Motion → Geometry → Automate motion** or open `examples/Automated-Motion.json`. Strength, cycles and the seed control a smooth variation in the 4D angles, drift and spin. Disabling it remembers the intensity. Original, Gentle, Orbit, Fold and Extreme change geometry movement independently of your camera and scene timing.
* The sliders reach ±720° on each plane, ±64 twists, drift 0–8, ±128 turns, swings or spins per loop and 0.125–32× speed. Very rapid motion can appear to reverse or stop at low frame rates. Increase fps or reduce the movement.

## Speed, repeats and resolution

**Export speed** changes the length of each complete loop for both preview and export. At 2×, a 36-second scene takes 18 seconds. **Export loops** repeats the completed cycle 1 to 100 times. The preview Loop checkbox is independent. Frames per cycle are rounded to the nearest whole frame. The displayed duration accounts for this. Each cycle excludes the repeated endpoint. Changes to speed, frame rate and seconds preserve the position within the cycle. Choose **Edit → Preferences → Keep elapsed time when retiming** to keep elapsed seconds instead. **Reverse** runs scene motion backwards. Film grain follows output frame order and **1×** restores normal speed.

Choose a preset or enter even dimensions from 64 to 32,768 on each axis. Swap width and height for portraits. Enter 1–1,000 fps, including decimals or rational rates such as `60000/1001`. Click **Apply** or press Enter. The preview targets at most 60 fps and uses a reduced resolution. Export generates every requested frame offline. Higher export settings need more time and disk space.

**Compare ends** puts the final frame beside the first. **Render up to 2 s** exports a short clip with your current resolution, rate, codec and camera. One-frame loops can be saved with **Save PNG**. Encoder and loop checks are separate, timestamped and marked out of date after a change. The footer provides job cancellation, **Status** and **Open folder** after a save.

**Output → Render checks and estimates → Check loop** compares the seam against nearby frame changes and checks periodic repetition. This is a diagnostic at up to 1,920 pixels on the longer side. It needs at least four frames. A sharp intentional pulse can raise a warning. For fast turns, review the video at your target frame rate.

Large frames render in overlapping tiles. The preflight estimate covers the renderer, excluding image decoding, encoder buffers, other windows and driver overhead. The shape limit is four million effective points. Very large or fast video formats may exceed encoder, player or hardware limits. For these, choose **PNG sequence** and a parent directory. CodeThread creates a numbered folder with frame files and timing information. Stopping a sequence retains completed frames. The cost of uncompressed output rises quickly, so check available space first.

## Backgrounds

- **Vignette** keeps the original dark falloff.
- **Solid** uses the selected background colour without falloff. Click the swatch or use the first hex field under **Edit colours**.
- **Picture** opens a local PNG, JPEG, WebP, BMP, GIF or TIFF. You can also drop the image on the editor. **Fill** crops centrally, **Fit** shows the whole picture with the selected colour behind it and **Stretch** fills the canvas. Opacity blends with the background colour. Animated files use a still frame. The file limit is 128 MiB and decoding has a memory limit.
- **Transparent** removes the background. Choose RGBA PNG, PNG sequence or ProRes 4444 MOV with alpha. MP4 is reserved for opaque output. Some video players show transparent areas as black. Check the file over a second layer in a compositing editor.

**Picture scenes embed the original image file, including any metadata it contains.** Switching away from Picture drops it from the current scene. Save to a new file to make a copy without the picture.

## Choose and edit colours

In **Light → Colour sets**, pick a collection from the dropdown and click a card. The preview updates immediately. **Prev** and **Next** step through the library. Switch sets at a fixed frame with playback paused to compare lighting. The six collections are Signature, Ocean, Ember, Botanical, Electric and Tonal. Violet Mint matches the app identity. Obsidian is the original default.

- **Edit colours** opens all nine roles. Click a swatch to use the picker or click the hex field, type or paste a value such as `#49F4C1` or `#AFD`, then press Enter. Invalid values leave the last valid colour in place.
- **Copy all** copies nine values. Choose **Paste set**, paste nine hex codes separated by spaces or commas, then choose **Apply colours**. Use the order shown in the editor, from Background to Highlight.
- **Undo colour** and **Redo colour** cover palette and background colour edits. **Restore colours** applies the original Obsidian palette. **Reset** sits beside Undo and Redo. It resets the active section. Motion resets geometry motion or camera settings according to the selected tab. Activity returns to simulation and stops live updates. Undo restores scene settings. Reconnect any live feed separately. Right-click an individual slider to reset its value. Type in the numeric field for precise adjustments.
- **Save set** stores a named copy in the Saved collection for reuse across projects. Each is a separate file in `%LOCALAPPDATA%\CodeThread\palettes`. To remove a set, select it under Saved, choose **Remove saved set** and confirm. Saved scenes include their own colours.
- The app theme and branding stay fixed. The output uses additive blending, glow and a background vignette, so sampled pixels can differ from the colour codes.

## CodeThread branding

The app uses violet (#AB87FF) brackets and a mint (#49F4C1) thread. The Windows executable embeds a nine-size icon from 16 to 256 pixels, with a dark outline at small sizes. The editor uses the full wordmark. Cinema mode and all image and film exports stay free of branding. The assets folder includes the editable SVG files, transparent PNGs and Windows ICO.

## What the light represents

CodeThread starts with a neutral simulation. No project is open. Select a folder, Git repository or trusted workspace in **Activity**. Multi-root workspaces use project folder names. Single projects use folders and a root files group, or filenames in a flat directory. The four primary streams are ranked by included bytes. More than four groups share the fourth stream after the three largest. Inferred routes start on their source stream and parallel tasks can fan out. In Obsidian mode, source sizes initialise timing weights for the simulated split. A single file or pasted text uses four simulated streams. The join waits for the slowest branch and any retry. Return pulses travel backwards.

Each strand follows a periodic spline with faceted chords, an expanding cross section and a seeded offset. Opposite windings cross through the same structure. The shader applies orthogonal XW, YZ and ZW rotations, projects 4D to 3D and applies the camera orientation before the final perspective projection. Additive floating-point rendering and a multiscale glow pass preserve fine edges. The four streams share the same continuous path outside the central split.

Use **Randomise shape**, **Randomise motion** or **Randomise light** at the top of the corresponding section to vary only its unlocked settings. Shape covers geometry and seed. Motion covers geometry movement and automation, keeping the camera and speed. Light covers the thread palette, material, taper, contrast, grade and pulse energy. The seed can affect how existing automation looks. Keyframe overrides still apply.

Click the die beside a padlock to randomise just that setting, even when locked. The lock stays in place. The palette die changes only unlocked thread colours. Use **Undo** or **Redo** to step through individual changes.

Use the padlock beside a setting to exclude it from **Randomise all**. A closed mint lock keeps the value, while an open lock allows it to vary. **Lock all** then unlock individual controls to explore just those settings. **Unlock all** clears every lock. The palette lock covers all eight thread colours. Use **Edit colours** to lock them individually. Control point locks apply to the selected point and axis. Locks are stored in editor preferences and allow manual edits, preset changes, direct seed changes and undo/redo. They do not change the Library variation controls.

In **Shape**, **Random seed** changes just the seed. **Reset seed** returns it to 7389. **Randomise all** creates a new thread variation across geometry, material, colours and motion. It respects project sizing and preserves the source, background, camera, animation tracks, playback timing and output. Active keyframes still override their channels. **Undo** and **Redo** recall complete variations. Use **Save as** to reproduce a look later. Typing a seed alone leaves all other controls unchanged.

The original Obsidian Weave preset uses 164 filaments, 12 sections, 144 samples per section and seed 7389. The 36-second film uses exactly 1080 frames at 30 fps. Phase is computed modulo the frame count. Events from earlier cycles are included from the outset. The final sample is 1079/1080 of the period so there is no repeated endpoint. H.264 is lossy. Pixel values can vary slightly across encoders, graphics drivers and GPUs.

## Import a project or text

Open **Activity**. CodeThread reads a snapshot each time you import.

Project imports use recognised source files. Documentation, manifests, lockfiles, data, assets and common generated or vendored files are excluded from the weave. Detection uses file names and paths, so unusual source extensions can be missed. Choose **Text** or open an individual file explicitly to read other text.

Drop a file or folder onto the editor and choose an item. For several source files together, drop the containing project folder. Drops during Cinema, recording or an active import wait until the editor is ready. In Activity, **Include vendored source** opts into dependency source folders for explicit imports. The equivalent CLI option is **--include-vendor**. Folder monitoring keeps its own ignore rules. The excluded list explains common omissions. IDE selections use line numbers relative to the selection.

The canvas previews the project before you commit to it. Unless framing was explicitly edited, new project imports automatically fit the projected strands at 1× during playback and export. To disable automatic fitting, turn off **Shape → Geometry family, lens and GPU → Fit projected strands inside frame** after applying the project. Refresh preserves this choice. Saved zoom values now magnify the fitted view. Set Zoom to 1× to see the whole fitted weave. While the import preview is visible in Activity, Output or Queue, exports and new queue entries use that preview at the configured output resolution. **Save PNG** captures the playhead frame. Movies start at the beginning of the loop. Opening **Shape**, **Motion**, **Light**, **Effects**, **Labels** or **Animate** keeps the current import for editing. **Save as** keeps it too. The playhead stays in place. **Undo** steps back through edits and then restores the previous scene. **Library** leaves the import pending. Apply or cancel any draft key in **Animate** before exporting. While still previewing you can choose **Discard** or **Use project**. To adjust project counts manually, turn off **Size weave from project** in Shape. The sliders start at the current project counts. Expand **Source files and analysis** to inspect the file list and inferred links. With the same scene settings, the same source produces the same Architectural weave. Dependency shape, file sizes, branches and the source fingerprint shape the folds. Pulses follow inferred imports and calls within each repository. When no links resolve, pulses show local activity. Use **Execution** with a trace for observed runtime behaviour. Use **Analysis details** to see how much was parsed. You can also open the bundled `examples/CodeThread-source.json` with **Open scene** to see CodeThread visualising its own Rust and shader source.

In **Activity**, choose a source under **Import from**. After applying an import, **Active source** shows the current analysis. Choose **Change…** to browse other sources, or **File → Import** to open the chooser directly. Cancel keeps the active source. The **Visualisation** dropdown explains which modes need code, a trace or Git history.

- **Project folder** reads a checkout including saved changes. **File or ZIP archive** opens a single file or archive. You can also drop a file or folder onto the window.
- **Workspace or solution** opens a project file such as a VS Code workspace or Visual Studio solution. Choose a trusted file because it may reference other folders.
- **Connect an editor** opens editor setup and refresh controls for VS Code, Neovim and other IDEs.
- **GitHub accounts** — open **Activity → Git repository or GitHub profile**, paste an HTTPS user or organisation URL and press Enter or **List repositories**. The picker uses curl and the public GitHub API to list repositories owned by that account in order of most recent push. In the repository pop-out, choose **One**, **Several** or **All**. After choosing **All**, untick individual repositories to switch to **Several** or use **Clear all** to start again. Filtering changes the visible list only. Close with **Escape** and reopen with **Choose repositories…** to continue with the same selection. **Releases** lets you choose a published source tag instead of the default branch. Choose **Import selected**, review the preview and click **Use project**. A combined import keeps separate project roots, with a shared 100,000 entry and 1 GiB uncompressed archive budget. Clear Git comparison before combining repositories or choosing a release. Refresh to see new pushes and releases. GitHub API rate limits apply.
- **Git** accepts the HTTPS clone URL of a repository on github.com, gitlab.com or bitbucket.org. For a private repository, enable **Use Git sign-in for private access** and use your configured Git credentials. Leave passwords and tokens out of URLs. Git must be on PATH. Imports use a temporary bare clone of the selected or default branch and analyse a Git archive at the requested revision. Submodules and Git LFS content are not fetched separately. For other hosts, use a local checkout.
- **Paste text or code** accepts prose, Markdown or pasted code. Choose the language if Auto guesses incorrectly. Plain text uses keyword patterns, adjacent words, recurring identifiers and a content fingerprint to adjust the simulated timing and branch weights. Edit the weights in the Obsidian Weave view.
- **Execution trace** reads Chrome Trace Event JSON, either an array or a `traceEvents` object. Try the synthetic `examples/sample-trace.json`. Complete events (X), paired events (B/E) and instants (I/i) are supported.

### Four modes

| Mode | What drives the weave |
| --- | --- |
| Obsidian Weave | Preserves the master geometry. The original activity model or imported text and source weights drive simulated events. |
| Architectural | Files and functions set the section and strand counts. Branches change density. Pulses follow sampled chains of resolved calls and returns, starting with entry points and visiting sibling calls in source order. Imports and file activity provide a fallback when no function links resolve. This is a static estimate. Import a recorded trace for observed order and timing. Entry points and frequently referenced functions brighten. Recursion changes winding and parallel work splits the flow. |
| Execution | Replays recorded event order and relative timings within one loop. Threads share four lanes. The display lengthens very short pulses and keeps up to 40 active pulses at once. |
| Evolution | Maps up to 256 recent first-parent commits from oldest to newest, evenly spaced. Changed lines drive pulse intensity and local expansion. Deletion-heavy commits reverse the flow. |

CodeThread begins in Architectural mode for parsed code or multi-file imports in the editor. Trace imports start in Execution mode. Modes that need missing data are disabled. **Shape → Size weave from project** sets automatic detail between 3 and 32 sections and 56 and 352 strands. Turn it off for manual control. Large graphs use representative routes. History is scoped to each root and merged chronologically. Commit pulses use the most changed file where it can be matched to the current snapshot. The weave does not rebuild every historical revision.

## Inspect a project and its activity

**File → Import** opens Activity. Local, Git, Text, Trace and IDE imports all stage a preview before replacing the current visualisation. Review workspace roots, language totals, included files, exclusions and links. Expand **Import options and Git comparison** and enable **Respect .gitignore files** before scanning to apply repository rules, including nested rule files. Click **Use project** to apply the preview or **Discard** to keep the current scene. Changing the source or scan settings requires a fresh preview. Failed reloads cannot apply an older result. ZIPs are snapshots and cannot use a Git comparison.

**Git comparison** accepts a branch or a range such as `HEAD~10..HEAD`. Choose a local Git folder or import a remote. In the preview expand **Compare revisions**, pick a branch and click **Reload comparison**. Choose the first and last commits, then reload. The first revision is excluded and the second sets the snapshot. Choose only **To** for all available history up to that revision. HEAD and its ancestors follow the selected branch. This uses a Git archive without switching the working tree. Clear the comparison to return to local saved files. Use a single repository folder when comparing refs. A normal multi-root import shows the merged timeline of matching files across roots.

Evolution follows up to 256 first-parent changes per root. Remote analysis fetches one extra commit for the boundary diff. A shallow boundary with no parent, unavailable history and unmatched files are reported. Pulse strength and direction use additions and deletions from matched paths only. Deletions or old names without a current path match are omitted. Use a full local checkout to compare older refs. Scope and warnings appear with the import.

**Event inspector** pauses the editor and shows active pulses. Use **Previous**, **Next**, the index and **Locate** to seek recorded events or commits. Execution shows trace names, thread IDs and timings. Evolution shows commit IDs and change counts. Very short pulses have a minimum two-frame display window, capped at one loop. The inspector separates source timing from visual duration. **Cycles** controls simulated cycles. Dispatch and parallel work share one combined timing weight. The simulation labels retry lanes and verification separately. **Keep the Obsidian geometry** uses the fixed master shape while keeping the selected activity source.

Recorded traces use up to 16,384 events across threads and time windows. **Files, links and coverage** shows retained and recorded counts per thread. At most 40 pulses are drawn together. More than 16,384 distinct threads cannot all be retained. Names, local paths, commit labels and source-level inspection details stay in memory and are omitted from scene saves. Reimport to see those labels again.

## Refresh a selected window

In **Activity → Connect an editor**, choose **Enable IDE refresh**. The copied window code is temporary. Keep it private. The listener accepts updates on this computer only, using loopback. Disconnect or close the window to invalidate the code.

- In VS Code, run **CodeThread: Connect to window**, paste the code, then visualise an active buffer, selection or project. **Toggle refresh on save** optionally updates the active buffer after saves. **Disconnect window** returns to opening new windows.
- In Neovim run `:CodeThreadConnect`, paste the code and use the commands below. `:CodeThreadAuto` toggles refresh of the current buffer after saves. `:CodeThreadDisconnect` clears the connection. Use `:CodeThreadSelection` without a range after leaving visual mode for exact selected characters. Explicit ranges always send complete lines, including `:10,30CodeThreadLines`.
- Other tools can invoke `CodeThread.exe --refresh CODE --open PATH` or use `--refresh CODE --editor-stdin buffer.rs` and close standard input after sending UTF-8. Buffer input is limited to 16 MiB and 15 seconds.

Review each refresh in Activity. The first connected code import in an untouched simulation chooses Architectural. Switching editor documents moves old pins to review. Automatic saves still queued in the editor are discarded when you disable automatic refresh. **Use project** preserves the camera, shape, palette, output and playhead, retaining the mode when supported. The latest update waits while a job or review is active. If clipboard transfer fails, choose **Reveal window code** and select the code manually. Keep it private. Auto-refresh is off by default.

### Connect an editor

In **Activity → Connect an editor**, choose the editor or use **Add IDE**. Keep the extracted package together. The integrations open a new window unless you connect one for refresh. If you save several times during a refresh, the connected editor sends the latest pending snapshot when the current refresh finishes. A folder import sees files on disk. The VS Code and Neovim buffer commands also see unsaved edits. No editor settings are changed automatically.

**Neovim** — Use **Copy Neovim setup** and paste the generated `dofile(...)` line into `init.lua`. Restart Neovim. The plugin uses `vim.system`, `vim.fs.root` and `getregion`. It was tested in headless Neovim 0.13. If you copy the plugin elsewhere, set `vim.g.codethread_exe` to the full executable path before loading it.

- `:CodeThreadBuffer` sends the current buffer over standard input.
- `:CodeThreadSelection` sends the last visual selection. You can also supply a range such as `:10,30CodeThreadSelection`.
- `:CodeThreadProject` finds a project marker near the current file and falls back to the working directory. Supply a local directory to override it.

**VS Code** — Select **Extensions → Install from VSIX** and choose `CodeThread-VSCode-1.3.1.vsix`. In a trusted local workspace run **CodeThread: Choose CodeThread.exe** from the Command Palette. Then run **Visualise active file**, **Visualise selection** or **Visualise project** under CodeThread.

**Visual Studio and JetBrains** — Choose the preset, then use **Copy program** and **Copy arguments** to configure an external tool in your IDE. They pass the saved solution or project folder.

**Other editors** — Choose **Add IDE**, enter a unique name and choose how the IDE supplies its input. Enter the IDE's own path variable without quotes. Save, then copy the program and arguments into the editor's external-tool settings. For **Folder of project file**, select a custom project extension to filter the picker if needed. CodeThread scans the parent directory. **Buffer via stdin** needs an editor that can pipe UTF-8 text and close the pipe. Saved profiles can be edited and removed. They live in `%LOCALAPPDATA%\CodeThread\ides.json` and contain the profile name, input type, variable and optional extension.

| Input | Example arguments |
| --- | --- |
| Folder, workspace or file | `--open "D:\Projects\Demo"` |
| Project marker for a custom IDE | `--project-file "D:\Projects\Demo\Demo.myproj"` |
| Editor text piped to standard input | `--editor-stdin "buffer.lua"` |

### Coverage and privacy

Local VS Code and Sublime Text workspace files can declare several folders. Visual Studio .sln and .slnx files provide project directories. JetBrains .iml files, .idea and .vscode folders, Xcode projects and common build manifests identify containing directories. Scans include other source files in these directories, even if a build configuration excludes them. Open trusted workspace files only. They can reference folders outside their own directory.

Tree-sitter parses Rust, Lua, C, C++, C#, Go, Python, Java, JavaScript, TypeScript and TSX. Modules represent files. Calls are estimated from names, scope and inferred imports. Ambiguous calls may be omitted and dynamic dispatch can be misidentified. Strongly connected groups reveal possible recursion. Source analysis never runs the imported program. Use a recorded trace for actual runtime activity.

Scans stream UTF-8 or BOM-marked UTF-16. Recognised source types without a parser and files over 4 MiB use text analysis. Binary or unreadable files are skipped. The scanner excludes nested symlinks, version-control metadata, common build and dependency folders and names starting with `.env`. Repository .gitignore rules are optional. ZIP imports read entries without extraction, with limits of 100,000 entries, 128 MiB per file and 1 GiB overall. Traces are limited to 128 MiB and sampled to at most 16,384 events.

Analysis and rendering are local. Remote imports contact the selected Git host. Source code, trace arguments, credentials, authors and commit messages are omitted from saved scenes. Detected project and stream names stay in memory. Saved analyses reopen with neutral labels. **Custom labels** are saved with the scene, so check them before sharing. A scene can still reveal fingerprints, structural relationships, change activity and relative timings. Review before sharing.

## Command line

Run these PowerShell examples from the extracted CodeThread directory. Piping the output makes PowerShell wait for the Windows GUI executable.

```powershell
.\CodeThread.exe --scene Obsidian.json --check-loop --mp4 Weave.mp4 | Out-Host
.\CodeThread.exe --input .\src --mode architectural --save Source.json --png Source.png --frame 270 | Out-Host
.\CodeThread.exe --scene Source.json --width 3840 --height 2160 --mp4 Source.mp4 | Out-Host
.\CodeThread.exe --text "parse input, compile, test and save" --seconds 12 --fps 30 --mp4 Review.mp4 | Out-Host
.\CodeThread.exe --repo https://github.com/octocat/Hello-World --mode evolution --check-loop --png History.png | Out-Host
.\CodeThread.exe --trace examples/sample-trace.json --frame 320 --png Trace.png | Out-Host
.\CodeThread.exe --list-palettes | Out-Host
.\CodeThread.exe --scene Obsidian.json --palette "Violet Mint" --png Mint.png | Out-Host
.\CodeThread.exe --scene examples/Violet-Angular.json --width 7680 --height 4320 --preflight | Out-Host
.\CodeThread.exe --input .\src --ignore --mode architectural --fixed-weave --check-loop | Out-Host
.\CodeThread.exe --scene Obsidian.json --speed 2 --reverse --repeat 3 --fps 60000/1001 --spin -2 --orbits 0,1,0 --mp4 Motion.mp4 | Out-Host
.\CodeThread.exe --background transparent --palette "Violet Mint" --png Overlay.png | Out-Host
.\CodeThread.exe --background transparent --seconds 4 --mov Layer.mov | Out-Host
.\CodeThread.exe --background "#102039" --picture .\assets\CodeThread.png --fit contain --opacity 0.25 --png Still.png | Out-Host
.\CodeThread.exe --straight 0.5 --square 0.4 --profile-square 0.85 --seconds 2 --fps 24 --sequence Frames | Out-Host
.\CodeThread.exe --help | Out-Host
```

Load a scene before applying overrides. CLI project imports default to Architectural. Without an import or scene the default is Obsidian Weave. Use `--mode` to override it, `--private` for configured Git credentials and `--manual-detail` for manual counts. Use even dimensions from 64 to 32768 pixels per axis, 1 to 1000 fps, 1 to 3600 seconds and 1 to 16 launches per loop. The product of filaments, sections and samples must stay at or below four million. Large exports depend on available GPU and system memory, disk space and encoder support. Extreme settings can move the weave outside the frame.

Use `--range TO` or `--range FROM..TO` to select history. For camera movement and automation, try these examples.

```powershell
.\CodeThread.exe --scene Obsidian.json --camera 0,0,0.94 --camera-sweep 30 --camera-tilt 12 --camera-push 0.08 --camera-cycles 1 --auto-motion 0.65 --seconds 12 --check-loop --mp4 Camera.mp4 | Out-Host
.\CodeThread.exe --scene examples/Automated-Motion.json --auto-motion 2 --auto-cycles 3 --camera-turns -1 --save Orbit.json | Out-Host
```

## Build and check

Use a current stable Rust toolchain with the Windows MSVC build tools. The project uses Rust 2024. Tests include GPU rendering and an offscreen editor. These commands use the supplied lockfile.

```powershell
cargo build --release --locked
cargo test --release --locked
cargo clippy --release --locked --all-targets -- -D warnings
```

The editor bridge checks use synthetic documents and simulated helper processes. The packaging tests use temporary files and do not run WiX.

```powershell
node --test tools/Test-VSCode-bridge.cjs
nvim --headless -u NONE -i NONE -n -l tools/Test-Neovim-bridge.lua
py -B -m unittest discover -s tools
```

Optional Rust tests exercise live GitHub requests, the native Windows tray, FFmpeg and large GPU workloads. Set `CT_PUBLIC_REPO` to an HTTPS GitHub repository with published releases. Run `cargo test --release --locked -- --ignored --test-threads=1` on an interactive Windows desktop with the required tools installed. The tray test briefly shows a menu. For separate CPU and GPU measurements, `tools/Measure-CodeThread.ps1` launches the supplied binary, minimises it, restores it and closes it. Use `-LogDirectory` to direct measurements to an existing folder.

### Code organisation

The build produces `target\release\CodeThread.exe`. Rebuild after changing source files or shaders.

| Responsibility | Source files under `src/` |
| --- | --- |
| Application startup and command-line options | `main.rs`, `cli.rs` |
| Project loading, Git history and trace decoding | `project.rs`, `project/history.rs`, `project/trace.rs` |
| Source analysis and visual mapping | `structure.rs`, `activity.rs`, `mapping.rs` |
| IDE connections and live refresh | `ides.rs`, `bridge.rs`, `live.rs` |
| Scene state, animation and camera | `scene.rs`, `animate.rs`, `camera.rs` |
| Editor lifecycle, preferences and controls | `studio.rs`, `session.rs`, `controls.rs`, `workspace.rs` |
| Preview requests, playback and interaction | `preview.rs`, `motion.rs`, `transport.rs` |
| Rendering and shaders | `gpu.rs`, `weave.wgsl`, `light.wgsl` and the two `obsidian_*.wgsl` shaders |
| Export and queue recovery | `export.rs`, `batch.rs`, `batch/worker.rs`, `batch/precision.rs` |

## Licence

CodeThread is released under the [MIT licence](LICENSE). The Windows package includes third-party licences and font notices. Install FFmpeg and Git separately if you need their features.
