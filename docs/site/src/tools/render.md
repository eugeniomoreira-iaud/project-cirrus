# Render

Pick **Render** on the rail (the camera icon) to open the **Look** panel. The
look decides how the next still image is drawn: point size, see-through or
solid points, eye-dome lighting, edges, depth of field, fog and the image
adjustments, and the sun, sky, shadows and ambient occlusion that light solid
points. The panel groups them under **Points**, **See-through**, **EDL**,
**Edges**, **Depth of field**, **Fog**, **Image**, **Light**, **Shadows**,
**Occlusion** and **Output**.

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
If `looks.json` cannot be read, Nebula keeps it aside as `looks.json.bad`,
starts a fresh list and says so in the status line.

The look and the Output settings are saved with the scene.

## Light, shadows and occlusion

**Lighting** (0 to 1) mixes the lit colour over the flat one; at 0 the look is
flat, as in Classic and Draft. Lit points get light from a sun and a sky:
**Sun azimuth** and **elevation** (degrees; with **Auto** the sun sits behind
the view and to its left, 35° up), **Sun intensity** and **colour**, **Sky
intensity** and **colour**. **Place sun for this view** turns Auto off and
fixes the sun where Auto puts it now.

**Shadows** has a **Strength**, a **Softness** (the sun's angular radius in
degrees; soft shadows need several samples) and an **Area**, the edge in metres
of the square around the view's target that casts shadows. Auto covers what is
visible, up to 8 times the target distance, and widens for sparse clouds so
shadows stay closed. **Occlusion** darkens creases and corners: **Strength**
and **Radius** in metres, where Auto follows the view distance and the point
spacing. Occlusion and shadows apply to solid points; see-through points get
only the light on their faces.

Lighting needs normals. While Lighting is above 0, each shown cloud converted
without them gets the line `No normals in <name>: reconvert with normals for
lighting.` See [Opening clouds](../opening.md) for **Estimate normals**.

## Auto

See-through opacity, focus distance, aperture, the sun direction, the shadow
area and the occlusion radius can be **Auto**. While Auto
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
allows. **Shadow map** (Auto, 2048, 4096 or 8192) sets the shadow resolution of
the still; Auto uses 4096, or 2048 on a Low performance tier. The preview
always uses 2048. **Transparent background** saves the background as
transparent.

**Render still…** asks where to save the PNG, then renders. The status line
shows progress and, at the end, the time taken.

## Views and camera path

The **Views** tab (beside **Look**) saves the camera, which clouds and
folders are shown, their colour modes and point sizes, clip boxes, class
visibility and the look as a named view. **Add view** saves the current state;
**Apply** restores a view, **Update from current** overwrites it (its timing is
kept) and **Delete** removes it. Drag a row's handle to reorder. Every list or
timing edit is one undo step; Apply is not.

Each view after the first has a **Step**: the seconds spent travelling into it
(at least 0.1 s). Each view has a **Hold**: the seconds the camera rests on it.
**Frame rate** is 24, 30 or 60 fps. The panel shows the total time and frame
count. The camera follows a smooth curve through the views and eases to a stop
at the first and last view and at any view with a hold. Visibility and colour
fade between views (a cloud appearing or disappearing dissolves), and look
values blend; a change of mode (solid to see-through) cross-fades.

### Timeline

While Render is open and at least one view exists, a strip under the viewport
shows a ruler in seconds with a marker where the camera reaches each view.
Click or drag the ruler to scrub: the viewport shows the path's camera,
visibility and look at that time as the rendered preview (a mode cross-fade
previews the nearer mode). Play and Loop run it in real time. Drag a marker to
change the step into that view. Moving the camera or applying a view leaves
the timeline and returns to the live scene.

### Render path…

**Path output** in the Views tab, or **File > Render path…**, renders every
frame with the Output settings above as `<name>_00001.png`, `<name>_00002.png`
and so on in the chosen folder (default: the scene's folder). The PNG sequence
is always kept. **Resume** skips frames whose PNG already exists and decodes.
`<name>_report.txt` lists, per frame, the wait for detail and whether it timed
out or was limited by GPU memory.

When `ffmpeg` is on `PATH`, Nebula then makes the video in that folder with

```text
ffmpeg -y -framerate <fps> -i <name>_%05d.png -c:v libx264 -pix_fmt yuv420p -crf 18 <name>.mp4
```

Without `ffmpeg`, or if it fails, the status line shows this command so you can
run it yourself in the folder.
