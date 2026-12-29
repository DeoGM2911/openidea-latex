/** Connects the page and zoom buttons in `bar` to `viewer`. */
export function connectControls(bar, viewer) {
  const get = (name) => bar.querySelector(`[data-control="${name}"]`);
  get("back").onclick = () => viewer.goTo(viewer.page - 1);
  get("forward").onclick = () => viewer.goTo(viewer.page + 1);
  get("out").onclick = () => viewer.setZoom(viewer.scale / 1.2);
  get("in").onclick = () => viewer.setZoom(viewer.scale * 1.2);
  get("fit").onclick = () => viewer.setZoom("page-width");

  const update = () => {
    const count = viewer.pageCount;
    const now = viewer.page;
    get("place").textContent = count ? `${now} / ${count}` : "";
    get("back").disabled = !count || now <= 1;
    get("forward").disabled = !count || now >= count;
    for (const name of ["out", "in", "fit"]) get(name).disabled = !count;
    get("scale").textContent = count ? `${Math.round(viewer.scale * 100)}%` : "";
  };
  viewer.onChange(update);
  update();
}
