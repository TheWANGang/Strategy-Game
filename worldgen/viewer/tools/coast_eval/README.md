# Coast eval

Renders coastlines of fresh worlds so we can judge them side by side.

```sh
# headless GPU: apt-get install mesa-vulkan-drivers (lavapipe)
cargo build --release   # in worldgen/viewer
COAST_PER_KIND=1 target/release/worldgen-viewer --coast-eval out continents 4001 2 960 540
python3 tools/coast_eval/montage.py out sheets          # 2x2 per site + overview per seed
```

For each seed it picks sea-shore sites of four kinds, spread apart and off the map edge:
`beach` (low, gentle), `cliff` (land rising 60 m+ behind the shore), `mouth` (a river
reaching the sea) and `shore` (any). Each site is drawn at `close` (350 m half width),
`mid` (1.4 km), `far` (5 km) and `plan` (2.5 km, pitch 80). `stats.tsv` has shore profile
numbers per seed (shore height percentiles, share of shores above 10 m and below 3 m).

Before/after on the same sites: run the old build with `COAST_SITES=<new run>/sites.tsv`,
then `python3 tools/coast_eval/compare.py before after cmp close mid plan`.
