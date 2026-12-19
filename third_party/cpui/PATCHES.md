# FreeDrive patch to CPUI 0.4.0

Source: <https://github.com/DEEIX-AI/cpui/tree/e8edd7a956eecd9c3a9337678973c05d7eb5bd41>

This directory retains the CPUI library source and license. Its Cargo manifest is resolved from the upstream workspace. Upstream website guides and their documentation-only test module are omitted; application runtime source is retained. The local README links to the upstream documentation.

FreeDrive adds one application-wide icon painting callback at the existing `Cmd::Icon` paint branch. The callback receives the exact icon name, rectangle, color and clip. FreeDrive uses it to draw the original Solar Linear SVG geometry through resvg on the CPU, including icons requested internally by CPUI widgets. The default renderer is unchanged when no callback is installed. Layout, keyboard input, accessibility and widget behavior remain upstream implementations.

The callback is installed once before any windows or offscreen renderers are created. Select/combobox arrows, menu checkmarks and checkbox marks also route through it when installed via non-interactive `icon_leaf` nodes (without calling `part_of_parent`, which only pops canvas widgets); their default upstream painting stays available without the callback. Raster masks are cached at their physical pixel size. Theme colors are applied when painted, avoiding one cache entry per animation color.

Overflowing scroll areas (`Ui::scroll_area`, `Ui::virtual_list`, and matching `Table` header band right padding) automatically reserve upstream's `GUTTER` (`14.0` logical pixels) on the scrollbar's edge whenever `.scrollbar_gutter()` is not explicitly set and `Scrollbar::Never` is not active (`padding.right` for vertical overflow and `padding.bottom` for horizontal overflow), and trigger a same-frame relayout when overflow state changes, preventing scrollbars from overlapping controls, dropdown options, table rows or focus rings.
