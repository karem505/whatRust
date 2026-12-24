On macOS, clicking a whatRust notification did nothing. The banner was sent through
`tauri-plugin-notification`, which drops the handle, and on macOS dropping the handle is what
sends it, so nothing was left waiting for a click.

- `notify-rust` 4.19 on macOS. 4.18 never asked `mac-notification-sys` to wait for a click, so
  `wait_for_response` returned at once and every click was lost.
- `notify.rs`: the macOS banner is sent through notify-rust directly and the handle is kept on a
  thread that waits for the click. The notification sound still follows the app's Notification sound setting, as it did through the
  plugin before. Linux keeps its existing path with two added arguments;
  Windows is untouched.
- `window.rs`: `show_for_notification` activates the app before showing, on the main thread.
  Without it an accessory app (menu bar mode, no Dock icon) ordered the window front but never
  became active, so the window stayed behind whatever had focus.
- `bridge.js` and `commands.rs`: each page `Notification` gets an id that travels with the
  banner; a click sends it back and the page's own click handler runs, so WhatsApp opens the
  exact conversation. Listeners added with `addEventListener` were previously discarded and are
  now kept.
- At most 8 banners wait at a time; past that they are still shown, and a click just raises the
  window.

## Testing

macOS 27.3, MacBook Pro M1, built from source: the banner shows with its sound, and a click
while the app is closed to the tray brings the window up and opens the conversation that
messaged. `node --test src-tauri/resources/notifications.test.mjs` passes, including a new test
for the click path. Windows and Linux were not tested; their code paths are unchanged apart from
the two added arguments.

## Related

#216 does the same thing on Linux through the page's own notification click. This is the macOS
half of it.
