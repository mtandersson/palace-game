# card-table-macroquad

GPU-backed card drawing for an existing Macroquad window. The host owns the event loop, camera, layout, input and rules. Pass only an authorized face or a non-identifying back.

`CardRenderer::with_art(faces, back)` loads the two caller-selected sets. They may come from your own atlas or from [card-table-assets](../card-table-assets/README.md). The renderer contains no artwork; there is no hidden fallback. Replace either side without uploading the other using `replace_faces` or `replace_back`.
