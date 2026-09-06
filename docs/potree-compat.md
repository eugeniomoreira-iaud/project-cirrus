# Potree compatibility

Cirrus uses the Potree 2.0 directory layout. Automated checks cover reading a
PotreeConverter 2.x octree and comparing Cirrus conversion of the same input.

The reference fixture and Cirrus output use different cubic root placement:
PotreeConverter anchors the cube at the tight minimum, while Cirrus expands the
tight bounds around their center as required by the Cirrus format specification.
The compatibility test therefore validates that each root is cubic, then checks
equal point totals and decoded point multisets within the sum of both outputs'
quantization steps.

## Automated check

Fetch or generate the external fixture, then run its ignored tests:

```powershell
powershell -File scripts/fetch-potree-fixture.ps1
cargo test -p cirrus-core --test potree_compat -- --ignored
```

On Linux or macOS, use `./scripts/fetch-potree-fixture.sh` for the first command.
The fixture is stored under `tests/fixtures/external/`, which is gitignored.

The first test opens `lion.octree`, traverses every hierarchy node, decodes its
points, and checks the sum against `metadata.points`. The second converts
`lion_takanawa.copc.laz` with Cirrus and compares both decoded point multisets.

## View Cirrus output in Potree

This is a manual acceptance procedure. A successful automated compatibility
test does not record a viewer result.

1. Clone and run the Potree viewer:

   ```bash
   git clone https://github.com/potree/potree.git
   cd potree
   npm install
   npm start
   ```

2. Convert a cloud and copy the directory into the viewer:

   ```bash
   cargo run -p cirrus-core --bin cirrus-convert -- church.laz -o church.octree
   cp -r church.octree /path/to/potree/pointclouds/
   ```

3. Copy an existing Potree example HTML file and replace its point-cloud load
   call with:

   ```javascript
   Potree.loadPointCloud("../pointclouds/church.octree/metadata.json", "church", event => {
     viewer.scene.addPointCloud(event.pointcloud);
     viewer.fitToScreen();
   });
   ```

4. Open the example through the development server. Check the scale and
   position, RGB values, sidebar point total, and loading of deeper levels while
   zooming. Record the viewer revision and observed result when accepting a
   release.

### Recorded viewer check

The procedure passed on 2026-09-05 with Potree 1.8 revision `5636cd4` and
Chrome 152.0.7977.76. The 289,203,828-point LAS output rendered at the expected
scale and position, with 1,942,615 points from 39 nodes visible under a
2-million-point budget. Hierarchy and octree range requests completed without
browser errors. Because that source has zero-valued RGB, a converted
160,000-point colored surface separately verified the `rgba` path: all points
rendered with the expected gradient across 41 visible nodes.

## Two-billion-point acceptance run

The remaining bounded-memory acceptance test needs a real multi-file dataset
and manual peak-RSS observation. On a 32 GiB Windows machine, run from
PowerShell:

```powershell
cargo build --release -p cirrus-core
$inputs = Get-ChildItem D:/data/city/*.laz | ForEach-Object FullName
& target/release/cirrus-convert.exe @inputs -o D:/data/city.octree --memory 19G --threads 8
```

Record the input point total, wall time, throughput, peak RSS, and output size
in `BENCH.md`.

An acceptance-scale multi-file run completed on 2026-09-05 using eight
250,000,000-point PLY files, `--memory 19G`, and 8 threads. A final repetition
started with 36.154 GiB available and reached a minimum of 30.938 GiB available
during conversion, satisfying the 32 GiB effective-availability condition. It
took 170.921 s at 11.7013 M points/s, peaked at 2.273 GiB sampled RSS, and
produced 672,841 nodes containing exactly 2,000,000,000 decodable points. A
full reader pass traversed every node and decoded the same total. The first
open of the final output took 2.945 ms, with a 2.016 ms median, passing the
50 ms target.
