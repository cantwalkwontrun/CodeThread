//! Hover descriptions shared by the inspector, search and animation tracks.
pub(super) fn page(name: &str) -> &'static str {
    match name {
        "Shape" => "Change the weave’s geometry, size, sampling, lens and graphics settings.",
        "Light" => "Adjust brightness, palette, glow and background.",
        "Motion" => "Set movement, rotation and camera paths. Use Animate for keyframes.",
        "Effects" => "Apply display and film treatments to the weave.",
        "Labels" => "Attach optional markers to imported files and functions.",
        "Activity" => "Import sources and choose how their activity drives pulses.",
        "Output" => "Set dimensions, frame rate, duration and export quality.",
        "Animate" => "Change individual settings over time with keyframes.",
        "Library" => "Browse presets, recovery copies and scene variations.",
        "Queue" => "Prepare and monitor render jobs.",
        "Find" => "Search for a setting and jump to its controls.",
        "Shortcuts" => "View or reassign keyboard shortcuts.",
        _ => "Open this panel.",
    }
}
pub(crate) fn setting(name: &str) -> &'static str {
    let name = name.strip_prefix("Effects · ").unwrap_or(name);
    match name {
        "Local" => "Read a local file, folder, archive or editor workspace.",
        "Git" => "Import a GitHub profile, organisation or repository and choose revisions.",
        "Text" => "Paste text or code to generate a weave.",
        "Trace" => "Drive pulses from recorded execution events.",
        "IDEs" => "Connect a local editor and configure its launch commands.",
        "Display" => "Show callouts, captions, inline tags or markers alone.",
        "Typeface" => "Set the font used for every source label.",
        "Marker" => "Choose the symbol drawn at each source point.",
        "Leader line" => "Choose how labels connect to their source points.",
        "Side" => "Choose a preferred side for this label or let CodeThread place it.",
        "Seed" => "Reuse a number to reproduce a procedural variation.",
        "Filaments" => {
            "Set the number of strands. More strands increase density and rendering work."
        }
        "Sections" => "Set how many regions the strands pass through in one circuit.",
        "Samples" => {
            "Increase the number of positions sampled along each strand for smoother curves."
        }
        "Straightness" | "Straight" => "Straighten the path between neighbouring control points.",
        "Squareness" | "Square" => "Push rounded bends towards angular corners.",
        "Square bundle" | "Bundle shape" => {
            "Change each bundle’s cross section from rounded to square."
        }
        "Scale" => "Enlarge or shrink the entire weave within the frame.",
        "Volume" => "Spread strands further from the centre of their bundle.",
        "Faceting" => "Emphasise angular faces along the weave.",
        "Twist" => "Wind strands around their path. Negative values reverse the direction.",
        "Stream split" => "Separate the parallel activity streams before they rejoin.",
        "Point" => "Choose which control point to edit.",
        "Geometry family" => "Choose the curve that forms the centre of the weave.",
        "Taper" => "Vary strand thickness along its length.",
        "Contrast" => "Increase the difference between light and dark tones.",
        "Aperture" => "Increase blur away from the focus depth.",
        "Focus depth" | "Focus" => "Move the sharpest plane towards or away from the viewer.",
        "Shutter °" | "Shutter" => {
            "Increase the portion of each frame used to simulate motion blur."
        }
        "Supersampling" => {
            "Render at a higher internal resolution to smooth fine edges. Higher settings require more GPU work."
        }
        "MiB per renderer" => {
            "Set the graphics memory budget for each renderer. Smaller budgets can require more tiles."
        }
        "Fit projected strands inside frame" => {
            "Fit the weave at 1×. Camera zoom above 1× can crop the edges."
        }
        "Thread width" => "Adjust the thickness of individual strands.",
        "Exposure" => "Brighten or darken the rendered weave.",
        "Bloom" => "Spread a soft glow around bright strands.",
        "Pulse energy" => "Change the brightness of moving activity pulses.",
        "Camera view" => "Adjust the viewpoint and record a camera path.",
        "Automate camera" => "Add a repeating sweep to the current camera view.",
        "Drift" => "Increase independent movement within the bundles.",
        "Bundle spin" => "Rotate the strands around their bundle over the loop.",
        "Export speed" => "Change the animation speed used for rendering and export.",
        "Reverse" => "Reverse the direction of the animation.",
        "FPS" => "Set how many frames make up one second of output.",
        "Quality (CRF)" => {
            "Lower values preserve more detail and usually produce larger H.264 files."
        }
        "Seconds" => "Set the length of one loop.",
        "Export loops" => "Choose how many times to repeat the animation in the movie.",
        "Width" => "Set the output width in pixels.",
        "Height" => "Set the output height in pixels.",
        "Mix" => {
            "Blend the effect stack with the untreated weave. Zero removes its visible contribution."
        }
        "Scanlines" => "Add horizontal dark bands like the lines on a CRT display.",
        "Phosphor mask" => "Simulate the fine pattern of coloured elements on a monitor.",
        "RGB separation" => "Offset colour channels to create fringes along edges.",
        "Light streaks" => "Extend bright highlights horizontally.",
        "Halation" => "Add a warm glow around bright details.",
        "Grain hold (frames)" => "Choose how many frames share each film grain pattern.",
        "Film grain" => "Add a fine noise pattern to the image.",
        "Dot matrix" => "Recreate a grid of soft display dots across the strands.",
        "Rolling scan" => "Sweep a bright band down the image three times per loop.",
        "Tape jitter" => "Shift narrow rows sideways like unstable analogue tape.",
        "Signal echo" => "Add a faint blue-green copy offset to the right.",
        "Diffusion" => "Scatter light around nearby strands for a softer lens.",
        "Monochrome" => "Blend strand colours towards neutral greyscale.",
        "Split tone" => "Tint dim threads blue and bright highlights amber.",
        "Posterise" => "Reduce smooth gradients to distinct bands of brightness.",
        n if n.ends_with(" strength") => {
            "Adjust this look's contribution to the mix. Set to zero to remove it."
        }
        "Edge falloff" => "Darken the edges of the frame.",
        "Vertical %" => "Move this label vertically by a percentage of the image height.",
        "Text size" => "Change the size of exported label text.",
        "Point radius" => "Change the size of each source marker.",
        "Line weight" => "Change the thickness of marker outlines and leader lines.",
        "Label backing" => "Adjust the opacity behind the text to improve readability.",
        "Opacity" | "Picture opacity" => {
            "Fade the background picture towards the background colour."
        }
        "Crop X" => "Move the output inspection area left or right.",
        "Crop Y" => "Move the output inspection area up or down.",
        "Autopilot" => "Blend in automatic changes to camera, drift and volume.",
        "Follow pulses" => "Increase how strongly the animation reacts to activity pulses.",
        "Speed ramp" => {
            "Positive values slow the motion near the loop seam. Negative values speed it up there."
        }
        "View angle °" | "Yaw" => "Orbit the camera horizontally around the weave.",
        "Tilt °" | "Tilt" => "Move the view above or below the weave.",
        "Zoom ×" | "Zoom" => "Magnify the weave without changing its geometry.",
        "Sweep °" | "Sweep" => "Set how far the automatic camera moves from side to side.",
        "Tilt range °" | "Lift" => "Set the vertical range of the automatic camera sweep.",
        "Zoom travel" | "Push" => "Set how far the automatic camera moves in and out.",
        "Sweep cycles" => "Repeat the camera sweep this many times per loop.",
        "Full turns" => {
            "Set complete camera revolutions per loop. Use negative values to reverse direction."
        }
        "Strength" | "Automation" => "Set how strongly automatic movement varies the geometry.",
        "Geometry cycles" => "Set how often automatic geometry movement repeats in one loop.",
        "XW degrees" | "XW" => "Rotate between the horizontal axis and the fourth dimension.",
        "YZ degrees" | "YZ" => "Rotate between the vertical and depth axes.",
        "ZW degrees" | "ZW" => "Rotate between depth and the fourth dimension.",
        "Outer turns" => "Set the number of windings around the outside of the curve.",
        "Inner turns" => "Set how often the path winds through the inner loop.",
        "Time samples" => {
            "Blend more instants per frame for smoother motion blur at the cost of longer renders."
        }
        "Cycles" => "Set how often the activity workflow starts during a loop.",
        "Radius" => "Set the local spread of strands at this point.",
        "X" => "Move this point horizontally.",
        "Y" => "Move this point vertically.",
        "Z" => "Move this point in depth.",
        "W" => "Move this point along the fourth axis before projection.",
        n if n.ends_with(" turns") => {
            "Set the number of complete rotations in this plane per loop."
        }
        n if n.ends_with(" swings") => {
            "Set how often rotation swings back and forth in this plane."
        }
        n if n.starts_with("Colour ") => "Set this colour channel from zero to full intensity.",
        n if n.starts_with("Point ") => {
            "Move the selected control point along this axis before projection."
        }
        n if n.starts_with("Radius ") => "Set the local spread of the strands at this point.",
        n if n.starts_with("Stage ") => "Adjust the relative duration of this activity stage.",
        n if n.ends_with(" Amplitude A") => "Set the size of the main wave along this axis.",
        n if n.ends_with(" Frequency") => {
            "Set the number of oscillations along this axis per circuit."
        }
        n if n.ends_with(" Phase (°)") => "Shift where this axis begins its oscillation.",
        n if n.ends_with(" Amplitude B") => {
            "Set the size of the second wave, which completes one extra oscillation."
        }
        n if n.starts_with("Custom ") => "Change this axis of the custom curve before projection.",
        _ => "Adjust the activity weight of this stream relative to the others.",
    }
}

#[test]
fn indexed_settings_have_explanations() {
    for name in super::controls_index::ALL
        .iter()
        .map(|e| e.0)
        .chain(super::controls_index::SOURCES)
        .chain(crate::finish::CONTROLS)
    {
        assert_ne!(setting(name), setting(""), "{name}");
    }
    let scene = crate::scene::Scene::default();
    for index in 0..crate::animate::CHANNELS {
        let name = crate::animate::param(&scene, index).0;
        assert!(
            name.starts_with("Lane ") || setting(&name) != setting(""),
            "{name}"
        );
    }
}
