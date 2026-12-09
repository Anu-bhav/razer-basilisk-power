# Troubleshooting

Start with the diagnostics bundle: tray menu → **Export diagnostics…**, or run
`basilisk-power.exe --diagnostics`. It writes
`%LOCALAPPDATA%\BasiliskPower\diagnostics-<date>-<time>.txt` and opens it. It
contains the version, OS, autostart state, `status.json`, LED colours, Razer HID
interfaces, widget file checks, and the relevant log tails. Skim it before
posting publicly: it includes local paths.

The live log is `%LOCALAPPDATA%\BasiliskPower\basilisk-power.log` (fresh per
launch, trimmed at 2 MB). Tray menu → **Open log** opens it directly.

## The widget says `NO SIGNAL` / `--`

The widget only trusts `status.json` when `updated_unix` is at most
`StaleSeconds` old (90 s). A stale feed deliberately hides the fill, percentage
and charging ETA rather than showing an old number.

1. Is the tray running? Check Task Manager, or launch
   `%LOCALAPPDATA%\BasiliskPower\basilisk-power.exe`.
2. Read `%LOCALAPPDATA%\BasiliskPower\status.json`. It should contain
   `updated_unix` and a recent `updated` time. A feed without `updated_unix` is
   treated as stale by design.
3. Look at the log tail: `no battery reading (asleep?)` is normal while the
   mouse sleeps and wakes on input; `Command timed out` usually means the dock
   relay is busy. The tray retries and recovers on its own.
4. Tray menu → **Refresh now** forces a read; **Reconnect devices** closes and
   reopens HID handles after a replug or re-pair.
5. If only the widget is stale, restart Rainmeter. It does **not** reload a
   skin whose `.ini` was replaced from outside the app; `deploy.ps1` restarts it
   for this reason. Right-click the skin → *Refresh skin* is the manual fix.

Freshness must always come from `updated_unix`. Do not reintroduce a `HHMM`
comparison; it breaks across midnight and time zones.

## The tray icon is missing or shows `NO DEVICE`

- Launch the exe from `%LOCALAPPDATA%\BasiliskPower`, not a stale copy in the
  repo build folder.
- `Another instance is already running, exiting` in the log means a second
  launch was blocked; use the existing icon.
- Check that the dock or mouse appears in the diagnostics under
  `HID devices (Razer VID 0x1532)`. No 0x00A4 (dock) / 0x00AA / 0x00AB (mouse)
  entries means Windows does not see the device — replug it.
- **Reconnect devices** is safe to use while the tray owns the handles. Avoid
  running the CLI colour tools at the same moment as a battery poll.

## The percentage looks wrong

- A successful 0 % report from the dock relay is an RF link blip, not an empty
  battery. The tray keeps the last known value instead of showing 0 %.
- While docked, the battery is reported through the Mouse Dock Pro
  (`0x00A4`); while wireless it comes from the mouse (`0x00AB`). The widget's
  source word (`DOCKED` / `WIRELESS`) reflects the charging flag, not physical
  dock presence.
- At 100 % the dock can stop asserting charging while the mouse is still on it,
  so `WIRELESS` at 100 % is expected. The protocol has no separate
  "on the dock" signal, and guessing from battery level would mislabel a
  just-lifted mouse.
- Charging is read from the dock relay's `0x1F` flag. A single failed read is
  ignored; the tray clears charging only after two consecutive failures, so
  one busy relay reply does not freeze or flicker the state.
- Hover the icon to force a throttled refresh (at most once per 10 s), or use
  **Refresh now**.

## LED colours are wrong or do not change

- Saved state lives in `%LOCALAPPDATA%\BasiliskPower\led-colors.txt`:
  `mouse=RRGGBB`, `dock=RRGGBB`, `brightness=NN`. The defaults are `160054`
  (purple) for both.
- Re-apply and read back with:
  `basilisk-power-cli --mouse-color 160054 --dock-color 160054 --brightness 100`
  then `basilisk-power-cli --get-color`.
- Fastest recovery without the picker: tray menu → **Reapply LED colours**. It
  reads the saved `mouse=`/`dock=` values and writes both again through the
  tray's open HID handle. The picker stays authoritative; this action never
  opens it and never guesses a colour from the device.
- On boot/reconnect, the tray restores the saved colours automatically only
  when the mouse is off the dock. If the first charging report says the mouse
  is docked, the tray leaves the dock's breathing animation alone and restores
  the colours when charging stops.
- The picker restores the saved brightness; a dock brightness read may return
  `0` even when the LEDs are on. That is a dock quirk, not a failure.
- Dock interface 0 is the usable control path on this hardware; interface 1
  returns `Access is denied`. Do not "fix" that by switching interfaces.
- Closing Synapse/Razer software is required — it can reclaim the HID devices.
- The mouse's own receiver and the dock relay behave differently: when the
  mouse is docked, colour writes go through the dock (`0x00A4`).

## The mouse lags for a few seconds after a short break

Symptom: after two or three minutes without moving the mouse, the first movement
is sluggish or the cursor freezes briefly, then recovers. Battery and charging
work normally afterwards.

Cause: the mouse's **own firmware power-save timeout**, not a tray read. The
factory value is **120 s**, so the mouse is already asleep at the two-minute
mark and the first movement has to wake the RF link. The tray now fixes the
controllable parts:

- After its first good battery read it asks the mouse for the timeout through
  the dock relay and raises it to the firmware maximum, **900 s (15 min)**, so
  an ordinary break no longer puts the mouse to sleep. This is re-applied once
  per tray run (for example after the mouse is power-cycled). Inspect or
  override it with:

  ```powershell
  basilisk-power-cli.exe --idle-time        # current value, in seconds
  basilisk-power-cli.exe --idle-time 900    # sleep only after 15 min
  ```

- After input returns from idle, the scheduler waits **5 s** before any HID read.
  A battery command in the same instant as the first movement competes with the
  mouse's wake-up input reports; the number may update a few seconds later, but
  the cursor comes first.
- A successful dock heartbeat is no longer counted as a failed RF read, so a
  normal wake no longer triggers a needless HID reset.

If the mouse still lags after a break **longer than 15 minutes**, that is the
mouse waking from its deepest sleep: 900 s is the firmware maximum, and no
software command can make that instant faster. Updating the mouse with Razer's
official firmware updater has been reported to fix the 10-15 s wake on this
model:

<https://mysupport.razer.com/app/answers/detail/a_id/4166>

The updater needs Windows, the mouse connected by cable, and a reboot; it is
not required for the 2-3 minute case above.

## The mouse does not come back after going idle / sleeping

Symptom: after a long idle period (or after the mouse slept), using the mouse
no longer shows up in the tray or widget. The only reliable recovery is to
unplug and replug the dock — even switching the mouse off and on does not help.

Two independent faults were addressed:

1. **Windows USB selective suspend** (was enabled on this machine) puts idle
   USB HID interfaces — including the Mouse Dock Pro relay — into a low-power
   state. The relay then stops answering feature reports until a physical
   replug. Disable it:

   ```powershell
   # via script in the repo:
   pwsh -File scripts\disable-usb-selective-suspend.ps1
   # or directly:
   powercfg /SETACVALUEINDEX SCHEME_CURRENT 2a737441-1930-4402-8d77-b2bebba308a3 48e6b7a6-50f5-4782-a5d4-53bb8f07e226 0
   powercfg /SETDCVALUEINDEX SCHEME_CURRENT 2a737441-1930-4402-8d77-b2bebba308a3 48e6b7a6-50f5-4782-a5d4-53bb8f07e226 0
   powercfg /SETACTIVE SCHEME_CURRENT
   ```

2. **The tray's wake retry waited for fresh user input and its HID retries
   blocked the worker for seconds.** A failed read used to spend up to
   10 × 500 ms on the RF relay, then the next retry required input newer than
   that attempt — so moving the mouse once during the failure could leave the
   widget blank indefinitely. The tray now:

   - asks the dock's own heartbeat (`00:bf`, transaction `0x3F`) only when the
     reading is stale or before the first read — the dock answers in about
     120 ms without touching the RF relay;
   - retries that heartbeat on a timer (5 s active, 15 s idle) regardless of
     new input, and reads the battery the moment the link returns;
   - treats an answered heartbeat as a healthy handle (whether it says up or
     down) — only an unanswered heartbeat or a failed RF read counts toward the
     reset threshold, so a normal wake no longer forces a HID reset;
   - bounds RF commands to 3 tries × 150 ms (well under half a second) and
     re-enumerates every 5 s, so a read never monopolises the dock's single RF
     relay long enough to stutter the mouse;
   - coalesces **every** read trigger (poll, hover, manual, charge probe, link
     probe) to at most one read per device per 5 s — the number may update a
     little later, but the mouse must never hitch;
   - resets and reopens the HID handles after 3 consecutive failed reads while
     the link is up, at most once a minute.

   Check the heartbeat yourself with:

   ```powershell
   basilisk-power-cli.exe --link
   ```

   `UP` means the dock sees the mouse; `DOWN` means the mouse is asleep, off or
   out of range. `DOWN` while the mouse is demonstrably on and moving means the
   dock firmware's RF relay is wedged — that state has no known software reset
   and needs the dock USB re-enumerated (replug or power-cycle). The tray logs
   one warning after about two minutes in that state.

If the symptom persists, use *Reconnect devices* from the tray menu — that
performs the same handle reset on demand.

## The mouse stutters or lags while you use it

Symptom: the cursor hitches for a fraction of a second, repeatedly, while you
are moving the mouse — even when it is not on the dock.

Cause: when the mouse is paired to the Mouse Dock Pro, its input and the tray's
battery reads share **one** RF relay. A tray read that retries for a long time
(the old 5 × 250 ms budget, ~1.5 s) keeps that relay busy, so input packets are
delayed and the cursor stutters. v1.0.4 shipped that long budget and also ran a
heartbeat before every read; both made the contention worse.

The tray now keeps each read well under half a second (3 tries × 150 ms),
re-enumerates every 5 s, only sends the heartbeat when the reading is stale
or before the first read, and coalesces every read trigger to at most one read
per device per 5 s.

v1.0.8 also stopped a full battery read on every 8-second input pause. That
probe is now a single charging command; a full two-command read only follows if
charging actually started. Previously the read was still in flight when the
user resumed moving, so short pauses felt jittery.

If the stutter persists, narrow it down:

- Note the exact times the cursor stutters and compare them with
  `%LOCALAPPDATA%\BasiliskPower\basilisk-power.log`. A full read logs
  `battery level:`; the pause probe logs `Input idle, checking for dock drop`
  and normally has no battery line after it.
- Close OpenRGB, Razer Synapse, and the LED picker one at a time. OpenRGB's
  Razer detectors include the Basilisk V3 Pro and Mouse Dock Pro; if it is
  running, it may hold the same HID interface.
- Move the dock to a rear USB port directly on the motherboard, away from
  USB 3.0 hubs and 2.4 GHz receivers.
- If the stutter is perfectly regular (for example every 5 s) even while moving
  continuously, it is more likely USB/RF interference or another HID tool than
  the battery poll: at a healthy level the tray's adaptive poll is hours apart.

## The time estimates look odd

- **Time to full** appears only while charging and only for a positive estimate.
  It starts from a learned level slope, then falls back to roughly 1 %/min.
- **Time left** appears off the dock. It learns from up to 6 h of samples
  (recorded at most every 15 min) and falls back to 8 %/h until a stable slope
  exists. A short or rising history is ignored rather than reported as a wild
  number.
- ETA values are clamped to sane bounds (1 min … 48 h for time left, 1 … 600 min
  for time to full).

## Autostart does not work

- Check `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, value
  `Basilisk Power`. The tray menu's **Start with Windows** item mirrors it.
- The stored value is an absolute path to the exe. If you moved or rebuilt the
  app, run `basilisk-power.exe --install-autostart` again.
- Disable with the menu item or `--uninstall-autostart`; it removes the value.
- Windows Task Manager → Startup apps can also show whether the entry is
  disabled at the OS level.

## Building, deploying and verifying

- The tray is a separate workspace in `app/` and needs GTK when built on Linux;
  cross-compile it for Windows and run the test exe there.
- Deploy only through `deploy.ps1`. It builds, copies, verifies SHA-256,
  restarts Rainmeter, health-checks the feed, and rolls back on failure.
- `verify.ps1` is the regression gate. It must pass before a feature is
  considered done. If it fails after a skin change, confirm Rainmeter actually
  restarted and is running — the gate starts it.
- PowerShell cannot execute scripts from a UNC path. Copy `deploy.ps1` and
  `verify.ps1` to a local folder first.
- In skin formulas, use nested ternaries for ranges. On the tested Rainmeter
  build `(level >= 0 && level <= 15)` evaluated true at level 50. This is
  documented in `REGRESSIONS.md`.

## Clean recovery

1. Exit the tray (menu → **Exit**) and stop Rainmeter's BasiliskPower skin.
2. Keep `led-colors.txt` if you want your colours; back up
   `battery-history.csv` if you want the history.
3