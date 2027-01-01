# Progressive Home loading

Each visible catalog has a place in the saved Home order. As soon as its first
page has titles to show, its cards are usable while artwork loads. A pending
catalog shows its title and placeholder posters. Keyboard and controller
navigation skip the placeholders. A cached shelf stays usable during refresh.

An empty or failed catalog without usable cached titles loses its placeholder.
When a catalog loads, its shelf takes the height of the tallest poster in
the preview. If the placeholder was entirely above the viewport, Home adjusts
the scroll offset by the change in height to keep visible cards in place.
Home removes the gap only when the shelf disappears.

The former eight-second wait for earlier shelves is gone. Addon requests
still use the HTTP client's 60-second timeout. Home runs
up to four catalog requests at once and starts follow-up pages after the
first pages have all returned or failed.

## Native regression test

The test holds the first and third local addons while the second responds.
It navigates to the second shelf with the down arrow and captures
`home-progressive.png`. After the first addon responds, the same card must
retain focus and its position on the page within one pixel. The test then
opens Library and checks that completing the last shelf leaves Library open.

From the repository root on Linux with GPUI's offscreen Vulkan renderer
and fonts available, run the following command.

```sh
cd apps/desktop-gpui
export NUVIO_APP_SMOKE_DIR="$(mktemp -d)"
cargo test --locked --offline --features offscreen-fixtures --bin nuvio-gpui \
  real_desktop_home_progressive_and_route_cancellation -- --ignored --test-threads=1
echo "$NUVIO_APP_SMOKE_DIR/home-progressive.png"
```

The test uses loopback addons. Its running time includes native rendering and
provides no estimate of real addon latency or physical GPU performance.
