# Render

Pick **Render** on the rail (the camera icon) to open the **Look** panel. The
look decides how the next still image is drawn: point size, see-through or
solid points, eye-dome lighting, edges, depth of field, fog and the image
adjustments. The panel groups them under **Points**, **See-through**, **EDL**,
**Edges**, **Depth of field**, **Fog**, **Image** and **Output**.

## Presets

The combo at the top of the panel applies a preset. The built-in looks are
Draft, Daylight, Illustration, Studio white, X-ray, X-ray white, Cinematic and
Classic. A new scene starts with Classic. Built-in looks cannot be changed;
edit one and the combo shows Custom.

**Save as…** stores the current look under a new name and **Duplicate** saves
a copy of it. **Rename** and **Delete** work on saved looks only. Saved looks
are shared by every scene and kept in `looks.json`, in the same folder as
`layout.json` (see [Files](../files.md)). A name already used by a built-in
look is refused.
If `looks.json` cannot be read, Cirrus keeps it aside as `looks.json.bad`,
starts a fresh list and says so in the status line.

The look and the Output settings are saved with the scene.

## Auto

See-through opacity, focus distance and aperture can be **Auto**. While Auto
is ticked the field shows, greyed, the value worked out from the current view;
editing the value turns Auto off.

## Preview and frame guide

While the Render tool is open the viewport shows the look as it will render.
The preview sharpens over 64 passes and starts again when you move the view or
change the look. Measurements, handles and the view cube stay on screen but
are never part of a render.

The viewport is dimmed outside the frame guide: the area of the output size's
shape. The still shows exactly what is inside the guide.

Leaving the Render tool returns to the normal view and frees the preview's
GPU memory.

## Output

**Size** offers 1920 × 1080, 3840 × 2160 or a custom size. **Samples** (1 to
1024) sets how many passes are averaged; more passes give smoother edges and
depth of field. **Detail** (1 to 4) sets how fine the points are; above 1 it loads finer points than the live view.
**Point budget** limits the points drawn; Auto uses the most your GPU memory
allows. **Transparent background** saves the background as transparent.

**Render still…** asks where to save the PNG, then renders. The status line
shows progress and, at the end, the time taken.
