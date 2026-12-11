# Controls, Mouse & Keyboard, DualSense, Steam Controller & Trainer Guide

---

## 1. Mouse & Keyboard (`LARP_CONTROLS=auto|mnk|pad`)

Stock `larp` only supported keyboard-as-gamepad buttons with no mouse input. Our **Enhanced Fork (v2+)** adds Raw Input (`WM_INPUT`) mouse camera look, mouse triggers, scroll-wheel cycling, PC keyboard key-cap prompts, and customizable `controls.ini` keybinds.

### Capturing & Releasing the Mouse
- In `auto`, an active physical controller takes priority. Keyboard/mouse mapping returns after the last active pad has been idle for 300 ms, or immediately when it disconnects. `mnk` keeps the configured bindings available regardless of past controller input.
- While captured, a sampled short button/trigger press remains available to the next current pad reading for up to 100 ms. This does not change key bindings, extend mouse movement or generate repeated presses.
- **Capture mouse:** Wait for startup shader compilation to finish, then **left-click inside the game window** (when no controller is active, or anytime when `LARP_CONTROLS=mnk`).
- **Release mouse:** Press **`F10`** (opens the settings overlay) or **`Alt+Tab`** out of the window.

### Default PC Keyboard & Mouse Bindings

| Action | Default Key / Mouse Button | Xbox Equivalent |
|---|---|---|
| **Move / Steer** | `W` `A` `S` `D` | Left Stick |
| **Camera Look / Aim** | **Mouse Movement** | Right Stick |
| **Shoot / Accelerate (Gas)** | **Left Mouse Button** *(or `X`)* | Right Trigger (`RT`) |
| **Aim / Brake / Reverse** | **Right Mouse Button** *(or `Z`)* | Left Trigger (`LT`) |
| **Sprint** | `Shift` | `L3` |
| **Confirm / Accept** | `Enter` | `A` |
| **Jump / Handbrake** | `Space` | `A` |
| **Crouch / Back** | `Ctrl` / `Backspace` | `B` |
| **Melee** | `B` | `X` |
| **Interact / Enter or Exit Vehicle** | `F` or `E` | `Y` |
| **Weapon / Item Wheel** | Hold `Tab` | Left Bumper (`LB`) |
| **Next Inventory Panel** | Middle click while holding `Tab` | `LB` + `RB` |
| **Take Cover** | `Q` or middle click | Right Bumper (`RB`) |
| **Cycle Weapons / D-Pad Left-Right** | **Mouse Scroll Wheel** | D-Pad Left / Right |
| **Look Behind** | `C` | Right Stick Click (`R3`) |
| **Focus / Special** | `CapsLock` *(default; configurable as `focus` in `controls.ini`)* | Left + Right Stick Click (`LS+RS`) |
| **Phone / D-Pad** | `T` for phone, arrow keys for D-pad | D-Pad Up / Down / Left / Right |
| **Map** | `M` or `V` | View |
| **Pause** | `Esc` or `P` | Menu |
| **Larp Settings Menu** | **`F10`** | — |
| **Larp Performance Overlay** | **`F9`** | — |
| **Borderless Window Toggle** | **`Alt + Enter`** | — |

### Controls profiles
`F10` → Controls starts with a **Controls profile** row. **Classic PC** is the default above and uses the game's **Default** controller scheme. **Modern PC** is the previous built-in layout. Picking a preset replaces the bindings and keeps the mouse options. Editing a binding saves the layout as **Custom**.

Use `profile = classic`, `profile = modern` or `profile = custom` in `controls.ini`. A file with an older or unknown profile name is recognised by its layout: the Classic PC layout loads as Classic PC, anything else as Custom. Existing Classic PC preset files pick up the inventory and puzzle shortcuts automatically. Edited layouts retain their bindings. Some INI names predate the game's Default layout. For example, `sprint` sends Xbox A, `crouch` sends L3, and `reload` sends Xbox B. The table above lists what those buttons do in the game.

### Sharing `F10` settings (export / import)
`F10` → Picture → **Export settings** writes every `F10` setting to `larp-settings-export.ini` beside `settings.ini` and shows it in Explorer; **Import settings** (same tab; `F10` → Display → Menu in the new look) reads such a file chosen in the Windows file dialog and applies it through the menu's own save. The file has `[larp-settings]` (`format`, `version = 1`), `[settings]` (the `settings.ini` options), `[menu]` (the menu's own options and start options) and `[controls]` (profile, mouse options, keyboard driving and, for a Custom profile, every binding). Unknown keys are ignored; invalid values are skipped, and the result line says how many were applied, skipped and ignored and whether some wait for the next start. Never exported or imported: folders and paths (`pipeline_cache_dir`, anything `*_dir` / path / DLL / device-like), and the memory budgets (`stream_budget`, `card_budget`), which depend on the machine. An option fixed by an environment variable or the command line is skipped.

### Vehicle Controls
- **Keyboard driving** (on by default in Classic PC, configurable with `keyboard_driving` in `controls.ini`). At the wheel, `W` / `S` are gas / brake, `A` / `D` steer, `Space` is the handbrake, and `Shift` / `Ctrl` lean.
- **No vehicle camera auto-center** (`vehicle_auto_center = 0`, or `LARP_VEHICLE_AUTO_CENTER=0`): in a vehicle the camera stays where you left it.

- **Horn / radio / headlights** (Classic PC binds `G`, `Q` and `H`). With keyboard driving enabled, these keys sound the horn, open the radio / vehicle menu, and toggle headlights.

- **Pilot-seat flight keys** (`flight_throttle_up/down`, `flight_yaw_left/right`, `flight_pitch_down/up`, `flight_roll_left/right`, `flight_fire`, `flight_gear`; unbound by default, the **Classic PC** profile binds the keys below): in the pilot's seat of a plane or helicopter the keys send the pad inputs of the game's aircraft scheme: throttle / climb `RT`, brake / descend `LT`, yaw left / right `X` / `B`, pitch and roll on the left stick, fire `RB`, landing gear `L3`. Classic PC profile defaults (the keys of upstream PRs #482 / #794 plus the numpad as alternates): `W` or `Num8` nose down, `S` or `Num5` nose up, `A` or `Num4` roll left, `D` or `Num6` roll right, `Q` or `Num7` yaw left, `E` or `Num9` yaw right, `Num+` / `Num-` throttle up / down (`LMB` / `RMB` are `RT` / `LT` as always), `Space` or `Num0` fire, `G` landing gear. NumLock must be on for the numpad keys. A key bound to flying does only that while flying; `LMB` / `RMB` stay `RT` / `LT`. `flight_mouse = 1` (or `LARP_FLIGHT_MOUSE=1`, off by default) flies pitch / roll with the mouse instead of turning the camera. Not yet verified in game: the aircraft pad mapping follows the scheme described in upstream PRs #482 and #794.

These need build 1.0.2.1 (checked at start) and change nothing when left off.

### Puzzle drag (swipe / drag / turn minigames)
When a puzzle shows the **R** stick icon, hold **R** or **Mouse5** and move the mouse in the indicated direction. You can keep the mouse still to hold the angle, or trace a circle to turn the stick. Release the button to center it.

Classic PC uses **Mouse4** for left-stick puzzles. Both drag bindings are editable in F10 or with `left_stick_drag` and `right_stick_drag`. The camera pauses during a drag. `stick_drag_range` (default 400 mouse counts) sets how far you move the mouse to reach the edge of the stick's range.

### Customizing Keybinds & Sensitivity (`controls.ini`)
`controls.ini` is **optional** (defaults work automatically without creating it). To customize bindings or sensitivity:
1. Copy [`docs/controls.example.ini`](controls.example.ini) into your main **`Larp\`** folder and rename it to **`controls.ini`** (next to `options.ini`).
2. Edit any key or sensitivity value and restart the game.

### Showing PC Key-Cap Button Prompts In-Game
With `LARP_PROMPTS=auto` (the default) the prompts start with key caps when `LARP_CONTROLS=mnk` is set or no controller is connected, and then follow the device you used last: an Xbox pad shows the game's own pictures, a PlayStation pad its symbols, a Steam Controller (2026) its L1 / R1 names, the keyboard and mouse key caps (not with `LARP_CONTROLS=pad`). A change shows in the prompts the game loads after it; those already on screen keep their icons until the game loads them again. To force key caps anyway (for example with a pad plugged in), set in `Larp\bin\launch.ps1`:
```powershell
$env:LARP_PROMPTS = 'keys'
```

---

## 2. PlayStation DualSense / DualSense Edge / DualShock 4

Enhanced `larp.exe` includes **native HID support** over **both USB and Bluetooth** — no third-party remappers needed!

1. **Close DS4Windows and Steam completely** before launching! Both tools intercept or create virtual Xbox controllers that conflict with native HID polling.
2. Connect your DualSense or DualShock 4 via USB or Bluetooth and launch `series-s.cmd` or `series-x.cmd`.
3. **PlayStation Prompts** (`Cross`, `Circle`, `Square`, `Triangle`, `L1`–`R2`, `Touchpad`) activate **automatically** when `LARP_PROMPTS=auto` detects a PlayStation controller.
4. **Full PS5 DualSense Features** activate **automatically** whenever a PlayStation pad is connected — including pads woken from sleep or plugged in **after** `larp` starts (build `1.0.2.1`; Xbox controllers keep stock Xbox rumble and trigger behavior while no PlayStation pad is connected, and with `LARP_PROMPTS=auto` the prompts follow the device used last, see section 1):
   - **Adaptive Triggers** (`LARP_DS_TRIGGERS=1`, default auto): byte-accurate PS5 trigger effects (`Weapon`, `Feedback`, `MultiFeedback`, `Slope`, `Vibration`, `MultiVibration`) on L2 & R2 over USB and Bluetooth. Active triggers are automatically released (`0x05`) and rumble motors stopped when the game exits so triggers do not stay stiff.
   - **R2 Vehicle Throttle Notch** & **PS5 Rumble Curve**: authentic PS5 70% R2 car throttle bump and PS5 dual-motor rumble split.
   - **Dynamic Light Bar**: follows the title's live PS5 light bar effects (e.g. flashing red/blue police lights) unless overridden via `LARP_DS_LIGHTBAR`.
   - **USB Audio Haptics & Speaker** (`LARP_DS_HAPTICS=1`, default auto): over USB, streams the title's `PadHaptics` submix to the actuators (channels 3–4 of the DualSense's audio endpoint) and, as on PS5, plays the pad-speaker sounds (effect route 6: the phone's ring and dial tones, …) on the **built-in speaker** (channels 1–2). `LARP_DS_SPEAKER=0` plays them on the TV instead; `LARP_DS_SPEAKER_GAIN_DB` sets the speaker's level (default 0 dB). The pad sends channels 1–2 to its headphone jack until told otherwise, so larp's HID reader switches it to the speaker while the speaker plays, and back to the jack when headphones are plugged into the pad, when the speaker is switched off, and on exit (`play.log`: `PlayStation pad audio: channels 1 and 2 to the speaker`). Bluetooth exposes no audio endpoint, so both need USB.
   - **Capacitive Touchpad** (`LARP_DS_TOUCHPAD`, default `auto`/`on`, USB and Bluetooth): on the world map (build `1.0.2.1`), **1-finger drag** pans the map and **2-finger pinch** zooms smoothly around the center reticle; during gameplay, deliberate **4-direction 1-finger swipes** emit D-pad taps (up/down/left/right) with deadzone and duration filtering to ignore accidental thumb brushes. Set `LARP_DS_TOUCHPAD=map` for map pan/pinch only, `split` to also split right-half clicks to `Menu` (left half stays `View`), or `0`/`off` to disable capacitive gestures (physical click stays `View`).
   - **Not with `SDL3.dll`:** the trigger effects and the light bar are sent by larp's own HID reader, which only runs while pads are read through XInput. If `SDL3.dll` is in `Larp\bin\` (or in the folder `LARP_SDL_PATH` names) and starts, SDL becomes the pad source and reads the gamepads it recognizes, a DualSense included, and larp's HID reader is not started, so the triggers and light bar get nothing from the game. `play.log` tells which path is active: `host pads: from SDL <version> (<path>)` means SDL, while `PlayStation pad connected` and `PlayStation pad active: ...` mean the HID reader. To get them, remove or rename `SDL3.dll`, or point `$env:LARP_SDL_PATH` in `launch.ps1` at an empty folder. See #1083 for reading PlayStation pads over HID even with SDL present.
5. **Optional Customization** (live in **`F10 → Controls → Pad`**, or via `Larp\bin\launch.ps1`):
   - **DualSense trigger intensity** (`LARP_DS_TRIGGER_STRENGTH`): scale adaptive trigger strength live between `Strong` (default), `Medium`, `Weak`, or `Off`
   - **DualSense light bar** (`LARP_DS_LIGHTBAR`): switch live between `Dynamic (game)`, `Off`, `Blue`, `Red`, `Amber`, `Magenta`, `White` (or set any `#RRGGBB` hex color in env)
   - **DualSense USB haptics & gain** (`LARP_DS_HAPTICS`, `LARP_HAPTICS_GAIN_DB`): toggle USB actuator haptics and adjust gain (`0` to `+14 dB`, default `+8 dB`) live in `F10 → Controls`
   - **DualSense speaker** (`LARP_DS_SPEAKER`, `LARP_DS_SPEAKER_GAIN_DB`): `$env:LARP_DS_SPEAKER = '0'` keeps the speaker silent (its sounds play on the TV); `$env:LARP_DS_SPEAKER_GAIN_DB = '3.0'` sets its level in dB (default 0)
   - `$env:LARP_DS_TRIGGER_RUMBLE = 'wall'` (use rigid wall instead of 28–80 Hz vibration for scalar trigger rumble fallback)
   - `$env:LARP_PROMPTS = 'xbox'` (if you prefer Xbox ABXY icons on a PlayStation pad)

---

## 3. Other Controllers via SDL3 (Switch Pro, 8BitDo, Generic Bluetooth/USB Pads)

Without extra files, `larp.exe` reads pads through **XInput**, which only sees Xbox controllers (and pads that pretend to be one). A Nintendo Switch Pro Controller, 8BitDo pads in Switch/Android mode, or a generic Bluetooth gamepad can work everywhere else in Windows and still do nothing in the game.

`larp.exe` can read those through **SDL3**'s gamepad API. It loads `SDL3.dll` at startup if the file is there; the package does not ship it.

1. Download the official Windows build from the [SDL releases](https://github.com/libsdl-org/SDL/releases): `SDL3-<version>-win32-x64.zip` (larp is built against SDL 3.4's headers; take a 3.4.x or newer release).
2. Extract **`SDL3.dll`** only, into **`Larp\bin\`** (next to `larp.exe`). To keep it somewhere else, set `$env:LARP_SDL_PATH` in `Larp\bin\launch.ps1` to that folder.
3. Start the game as usual. `Larp\logs\play.log` says which reader is in use:
   - without the DLL: `host pads: from XInput, which sees no DualShock 4 or DualSense: SDL3.dll not loaded from …`
   - with it, when a pad connects: `host pads: connected: <pad name>`
4. As with the DualSense, close Steam (Steam Input) and remappers such as DS4Windows / BetterJoy, so the pad isn't seen twice.

Notes:
- **Button prompts follow the device used last** (section 1): a pad connected after the start shows its prompts once a button on it is pressed, in the prompts the game loads after that. To keep one style, set it in `launch.ps1`, for example `$env:LARP_PROMPTS = 'xbox'`. Also make sure `LARP_CONTROLS` is not `mnk`.
- **Steam Controller (2026):** see section 4.
- **Input starts once pipeline compilation reaches 100 %**, the same as for any pad.
- **A DualSense read by SDL gets no adaptive triggers or light bar effects** (see section 2). Leave `SDL3.dll` out if you only play with a PlayStation pad.

### Nintendo Layout: Buttons by Printed Letter Instead of Position

SDL reports face buttons **by position**: the bottom button is Xbox **A**, which on a Nintendo pad is printed **B**. So when the game shows "A", you press the button labelled B (and X/Y are swapped the same way). The shoulders, triggers, `+`/`−` and stick clicks already line up (L/R = LB/RB, ZL/ZR = LT/RT, `+` = Menu, `−` = View).

To have the printed letters match the on-screen Xbox letters instead, give SDL a mapping with A↔B and X↔Y swapped. SDL reads `SDL_GAMECONTROLLERCONFIG` from the environment when it starts, and `launch.ps1` only clears `LARP_*` variables, so add this line to `Larp\bin\launch.ps1` next to the other `$env:` lines. It covers the **Nintendo Switch Pro Controller** over Bluetooth (`0500…`) and USB (`0300…`):

```powershell
$env:SDL_GAMECONTROLLERCONFIG = "0500b7e67e0500000920000000006803,Nintendo Switch Pro Controller,a:b1,b:b0,back:b4,dpdown:h0.4,dpleft:h0.8,dpright:h0.2,dpup:h0.1,guide:b5,leftshoulder:b9,leftstick:b7,lefttrigger:a4,leftx:a0,lefty:a1,rightshoulder:b10,rightstick:b8,righttrigger:a5,rightx:a2,righty:a3,start:b6,x:b3,y:b2,misc1:b11,`n0300b7e67e0500000920000000006803,Nintendo Switch Pro Controller,a:b1,b:b0,back:b4,dpdown:h0.4,dpleft:h0.8,dpright:h0.2,dpup:h0.1,guide:b5,leftshoulder:b9,leftstick:b7,lefttrigger:a4,leftx:a0,lefty:a1,rightshoulder:b10,rightstick:b8,righttrigger:a5,rightx:a2,righty:a3,start:b6,x:b3,y:b2,misc1:b11,"
```

- The mapping is SDL's own default for this pad with only `a`/`b` and `x`/`y` exchanged; `` `n `` separates the two lines.
- Other pads have their own GUID (the first field). Take that pad's default SDL mapping and swap the same four entries.
- Remove the line to go back to positional buttons. It is read only at startup.
- Updating larp replaces `launch.ps1`, so add the line again after an update.

---

## 4. Steam Controller (2026)

The Steam Controller (2026) (USB ids `28DE:1302`–`1305`, the Steam Controller Puck included) reaches the game in one of two ways: larp reads the controller itself through `SDL3.dll`, or the game gets Steam Input's emulated Xbox pad. Both give the game its rumble and Steam Controller button names; only the first gives larp the rear buttons, trackpads and gyro.

**Status:** larp reading the controller itself has been tried in the game (SDL 3.4.22, a Puck, Steam quit): every button, grip and trackpad worked; the gyro and rumble defaults below were changed after that test. Steam's emulated pad (started from Steam): the buttons and trackpads worked; the rear buttons and the gyro did nothing with the shortcut's default Steam layout, and turning Steam Input off for the game changed nothing (Steam still ran the controller through Steam Input). larp reading the controller in a game Steam started (below): the rear buttons, the gyro (while aiming) and the trackpads worked; the right trackpad turned too fast, no slower while aiming than not, and a resting thumb shook the camera. With the dead zone and 0.6 / 0.7 (the next test) the camera stayed still under a resting thumb and the rumble felt fine, but aiming still felt no slower: with 0.5 / 0.4 (below) aiming is clearly slower than not aiming. The game's haptic sounds in the grips (`steam_rumble_source`) felt fine and added no constant buzz, but left and right felt the same. With the stronger left/right contrast below (`steam_haptics_width`, and the rumble following a panned sound) left and right can be told apart; the right grip felt a little stronger, most of all while just driving, so the game's own rumble now goes the same to both grips (`steam_rumble_mix` 1, was 0.8). With that the left grip still felt a little weaker, so the rumble now leans a little to the left by default (`steam_rumble_balance` -0.1); with that both grips felt right.

| | larp reads the controller (`SDL3.dll`) | Steam's emulated pad (`steam_reader = steam`) |
|---|---|---|
| What the game reads | The controller itself, through SDL 3.4's Steam Controller driver | Steam's emulated Xbox pad, laid out the way the game's Steam Input layout says |
| Rear grip buttons L4 / R4 / L5 / R5, trackpads, gyro | Read by larp: see the `steam_*` settings below (trackpads, their clicks, Grip Sense and stick touch need SDL **3.4.10 or newer**) | Only what the Steam Input layout binds them to; the emulated pad has no rear buttons or gyro of its own |
| Rumble | Sent as the controller's own rumble command, spread over both grips and softened, with the game's haptic sounds in the grips, each on its side (`steam_rumble_*`, `steam_haptics_strength`), and the game's trigger effects and trigger rumble in each trigger's grip (`steam_trigger_*`) | Steam turns the game's rumble into the controller's haptics |
| Start it | From Steam, or without Steam (Steam quit, or its Desktop Layout set to nothing) | From Steam |

### larp reads the controller (the default)

1. Put `SDL3.dll` from an official [SDL release](https://github.com/libsdl-org/SDL/releases) (`SDL3-<version>-win32-x64.zip`, **3.4.10 or newer** for the trackpads, their clicks, Grip Sense and the sticks' touch; 3.4.0–3.4.8 read the grip buttons and the gyro only) into `Larp\bin\`, as in section 3.
2. Start the game one of these ways:
   - **From Steam.** Steam only adds `.exe` files: add `Larp\bin\larp.exe` as a **non-Steam game**, then in its **Properties → Shortcut** set **TARGET** to `"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe"`, **START IN** to your `Larp\bin` folder, and **LAUNCH OPTIONS** to `-NoProfile -ExecutionPolicy Bypass -File "<your Larp folder>\bin\launch.ps1"` (the script `series-x.cmd` runs). Steam runs its own controllers through Steam Input in any game it starts, even with Steam Input turned off for the game, and tells SDL to leave the controller alone. larp takes the Steam Controller (2026) off that list, reads it itself, and leaves Steam's emulated pad for it out (it uses that pad only while SDL does not see the controller). Keep the game's Steam layout a plain gamepad one that sends no keys or mouse moves, or the game gets those too. `play.log` shows `taken off SDL's ignore list` and `Steam's emulated pad for the Steam Controller (2026) is left out`.
   - **Without Steam:** quit Steam, or set Steam's **Desktop Layout** for the controller to nothing, and start `series-x.cmd`.
3. If Steam runs and did not start the game, Steam's Desktop Layout also turns the controller into keys and mouse moves, and the game gets both: `play.log` warns (`the Steam client is running and did not start this game`).
4. `play.log` shows `host pads: Steam Controller (2026): its grips, trackpads and gyro are read` when the controller connects, and `controls.ini: Steam Controller (2026) settings` with the settings in use.

### Steam's emulated pad instead

With `steam_reader = steam` in `controls.ini`, a game Steam started reads Steam's emulated Xbox pad, as Steam's layout for the game makes it. Steam tells larp which controller is behind it (Valve's documented Raw Input device name and the `SteamVirtualGamepadInfo` file), so the prompts still show the Steam Controller's names. `play.log` shows `host pads: Steam Controller (2026) through Steam Input`. The rear buttons, the trackpads and the gyro do only what the Steam Input layout binds them to (Steam's controller layout editor: for example the rear buttons to pad buttons, and the gyro *as joystick* with an activator such as the left trigger); larp's other `steam_*` settings do not apply.

larp does **not** use Steam's Steam Input API (action sets, Steam's own glyph images, `TriggerVibration` / `TriggerSimpleHapticEvent`): that API needs `steam_api64.dll` and a Steam app ID for the running game, and GTA VI on PC through larp is not a Steam app. larp does not make one up.

### The controller's settings (`controls.ini`)

The sticks, A / B / X / Y, the D-pad, the triggers, the bumpers, View and Menu act as on an Xbox pad. The rest, set in `controls.ini` (see [`controls.example.ini`](controls.example.ini)):

| Control | Default | Setting |
|---|---|---|
| L4 (upper left grip) | L3: sprint | `steam_l4` |
| R4 (upper right grip) | A: jump | `steam_r4` |
| L5 (lower left grip) | L3 + R3: focus / special | `steam_l5` |
| R5 (lower right grip) | B: crouch | `steam_r5` |
| Left trackpad | press a side to press that D-pad direction | `steam_left_pad` = `dpad` / `click` / `off`, `steam_left_pad_click` |
| Right trackpad | the thumb's movement turns the camera once it has moved past a small dead zone, 0.4 times as far while aiming; a press is R3 | `steam_right_pad` = `camera` / `click` / `off`, `steam_right_pad_click`, `steam_trackpad_sensitivity` (0.05–10, default 0.5), `steam_trackpad_aim_sensitivity` (0.1–5, default 0.4), `steam_trackpad_deadzone` (0–0.1 of the pad's width, default 0.01) |
| Gyro | turns the camera while aiming (left trigger past half way, on foot) | `steam_gyro` = `aim` / `grip` / `stick` / `always` / `off`, `steam_gyro_sensitivity` |
| Rumble | the game's rumble the same in both grips at 70 % strength (in a vehicle 0.9 times that), plus the game's haptic sounds, each grip its own side; a steady rumble (a car on the road) softened to 70 % | `steam_rumble_strength` (0–2, default 0.7), `steam_rumble_mix` (0–1, default 1), `steam_rumble_balance` (-0.5–0.5, default -0.3), `steam_rumble_steady` (0–1, default 0.7; 1 as it is), `steam_vehicle_rumble` (0–2, default 0.9; 1 as on foot), `steam_rumble_source` = `both` / `game` / `haptics`, `steam_haptics_strength` (0–4, default 1), `steam_haptics_width` (0–4, default 2) |
| Triggers | the game's trigger effects (a DualSense's adaptive triggers) and its trigger rumble felt in each trigger's grip; in a vehicle, R2 held at the throttle notch when within 0.05 of it | `steam_trigger_feel` (0–2, default 1; 0 off), `steam_trigger_hold` (0–0.15 of the pull, default 0.05; 0 off) |
| Phone | the controller plays the phone's sounds (the ones a DualSense plays on its speaker) as sound in its haptics, and the speakers play them too; or the controller alone; or as tones; or they stay on the speakers and the grips buzz while it rings | `steam_phone` = `both` / `controller` / `buzz` / `off`, `steam_phone_sound` = `audio` / `tones`, `steam_phone_volume` (0–2, default 1; 0 off) |
| Camera up / down from gyro and trackpad | not inverted | `steam_invert_y` |
| Who reads it in a game Steam started | larp | `steam_reader` = `larp` / `steam` |

- A binding names pad controls, several joined with `+`: `a b x y lb rb ls rs lt rt view menu up down left right` (or `l1 r1 l3 r3 l2 r2 back start select dpad_up …`), or `none`.
- "Aiming" is the left trigger past half way **on foot**: in a vehicle the left trigger brakes, and neither the gyro nor the trackpad's aiming speed comes on (where larp can read the seat, build `1.0.2.1`).
- `steam_gyro`: `aim` (the default) = while aiming with the left trigger; `grip` = while either grip is touched (Grip Sense; it reports a touch, not how hard you hold, so in practice the gyro is on whenever you hold the controller; with an SDL older than 3.4.10, which does not report it, while aiming); `stick` = while the right thumb rests on its stick (same fallback); `always`; `off`. The gyro's drift is measured while the controller lies still and taken off.
- `steam_rumble_mix`: how much of each grip's rumble also goes to the other grip. The game has a heavy motor (sent to the left grip) and a light one (the right grip), and an effect can lean on either: at `0` each stays in its own hand, at `1` (default) both hands get the same, at `0.8` each grip keeps 60 % of its own and takes 40 % of the other's. The two motors differ in weight, not in side, so left and right come from the haptic sounds (below), not from them. `steam_rumble_strength` then scales both (`0` turns the rumble off).
- `steam_rumble_balance`: moves all of the rumble toward one grip: the left grip's speed times 1 − balance, the right's times 1 + balance (`0` the same speed to both). The default `-0.1` (the left 1.1 times, the right 0.9 times, about 1.7 dB apart) is there because with the same speed sent to both grips the left one felt weaker; SDL's Steam Deck driver likewise gives the left side's rumble 2 dB more gain than the right, while its Steam Controller (2026) driver gives both the same and SDL 3.4 lets no one else set that gain.
- `steam_vehicle_rumble`: the game's rumble (its two motors, before the rest) in a vehicle, times its usual: after the D11 test (strength 0.8) driving on the road still felt a little strong, so the default strength became 0.7 and in a vehicle 0.9 times that. The haptic sounds and the trigger effects are not scaled by it.
- `steam_rumble_steady`: how much of a steady rumble the grips keep. Each grip's speed, all of it put together (the rumble, the haptic sounds, the triggers), has a floor that drops with it at once and follows it up over about 0.6 s; the grip gets its speed less the rest of that floor. So a rumble held at one speed, as a car's on the road, is felt at `0.7` (default) of it after a moment, while a hit, a shot or a crash on top keeps all it adds (on a road rumble at half speed, a full-speed hit still comes through at about 85 %). `1` leaves the rumble as it is. In the tests, driving on the road rumbled a little too strongly while hits felt right, and the game's own rumble ran nearly all the time while driving.
- `steam_rumble_source`: `game` is the game's rumble alone (as above). `both` (default) adds the game's haptic sounds, the ones a DualSense plays on its actuators: each grip follows its own side (left and right) of them, and takes the stronger of the two, the sound or the rumble, so nothing is felt twice as hard. `haptics` is the haptic sounds alone. `steam_haptics_strength` scales the sounds only, before `steam_rumble_strength`.
- `steam_haptics_width`: when a haptic sound is louder on one side, the louder grip gets its speed and the quieter grip that speed times (quieter side / louder side) to this power: `1` as the game pans the sound, `0` the same in both grips, `2` (default) the quieter grip clearly weaker. With `both`, a panned sound also pulls the game's rumble to its side (its quieter side is cut the same way, as far as the sound outweighs the rumble), as the rumble, nearly the same in both grips, would otherwise cover the difference. A sound the same on both sides changes nothing.
- The trackpad's aiming speed: the game itself turns the camera less while aiming, but its view narrows too, and in the tests aiming looked about as fast as not aiming on screen (with 0.7, and with 1.5 it was no faster). `steam_trackpad_aim_sensitivity` is what makes aiming slower.
- The gyro and right trackpad turn the camera through larp's direct camera hook (the one `LARP_MOUSE_CAMERA=direct` uses), only in builds that hook knows (`1.0.2.1`). A turn is dropped, not saved for later, while the game is not asking for the camera (menus, the map), while a weapon or radio wheel is open, and while the `F10` menu is open. `play.log` shows `mouse camera: direct 1:1 camera hook installed` with `steam_controller=true` when it is in.
- The left trackpad's press is not View, as a DualSense's touchpad press is.

### Button prompts

With `LARP_PROMPTS=auto` (the default) a Steam Controller (2026) shows its own names where they differ from an Xbox pad's: **L1 / R1** for the bumpers, **L2 / R2** for the triggers and **L3 / R3** for the stick clicks. A / B / X / Y, the D-pad, View and Menu keep the game's own pictures, because the controller uses the same letters and symbols. `$env:LARP_PROMPTS = 'steam'` shows these names whatever is connected. The names are drawn by larp as text; no Valve images are used.

### Rumble and haptics

The game's two rumble motors (low and high frequency) go to the controller: Steam turns them into the controller's haptics on the Steam route (its own settings apply there), and SDL sends them as the controller's own rumble command on the other, spread over both grips and at the strength set by `steam_rumble_mix` and `steam_rumble_strength`. Only one route carries them at a time, so nothing vibrates twice. On the Steam route the Xbox One trigger motors have nothing to go to and are dropped, as on any XInput pad; on the SDL route they go to the grips (below).

On the SDL route the grips can also follow the game's haptic sounds (`steam_rumble_source`, default `both`). The game mixes them into a stereo group of its own (`PadHaptics`, as for a DualSense's actuators, see section 2); larp's hook on the game's mixer (the one DualSense haptics use, build `1.0.2.1`) notes each side's loudest sample every mixer frame (5.3 ms), and SDL's thread turns those into the left and right grips' speeds: full at about -6 dBFS, still below -40 dBFS, held 12 ms and fading over about 50 ms, sent at most every 10 ms. SDL 3.4 can only give this controller a speed per grip, not the sound itself. `play.log` shows `host pads: the game's haptic sounds reach the Steam Controller (2026)'s grips` the first time one is heard, and every 30 s while anything sounded or rumbled `host pads: haptic sounds, last 30 s:` with how often one side of the sounds was at least twice the other, each side's mean and loudest level, and how often the grips were a quarter of full or more apart. Whether the game pans its haptic sounds at all is not known yet; that line tells. With `LARP_DS_HAPTICS=0` or `LARP_DUALSENSE=0` the hook is not placed and the grips get the game's rumble alone (`play.log` says so).

### Trigger effects in the grips

The controller's triggers have no motors of their own, so on the SDL route the grips stand in for them (`steam_trigger_feel`, default 1; `0` off). larp takes the trigger effects the game gives a DualSense's adaptive triggers (the hook of section 2, build `1.0.2.1`; it is placed even without a PlayStation pad, and taken from while a Steam Controller (2026) is connected), and as each trigger moves through them, that trigger's grip gets:

- a short click (40 ms) where a resistance begins, pulled in or let out (`Feedback`, `Weapon`, `Slope`, and a zone of `MultiFeedback` stronger than the one before it), the stronger the resistance the stronger the click;
- a stronger click where a `Weapon` resistance gives way (the trigger pulled through it);
- a `Vibration` or `MultiVibration` effect at half its amplitude, while a finger is on the trigger (past 5 % of its pull);
- the game's Xbox trigger rumble (the Xbox One's trigger motors) at 35 %, on foot only: in a vehicle the haptic sounds and the rumble already carry the road (at 70 % and in vehicles too, driving on the road and through bushes rumbled too strongly in the first test).

Each grip takes the strongest of these and its own rumble (above), so nothing is felt twice as hard; they are scaled by `steam_trigger_feel` and `steam_rumble_strength`, and lean as `steam_rumble_balance` says. In a vehicle the PS5 build gives R2 a notch at 70 % of the pull (larp's port of it, see section 2); with `steam_trigger_hold` (default 0.05) R2 within that much of where the game's R2 resistance begins is sent as right at it, so a steady pull keeps a steady pace, as the notch gives on a DualSense. `play.log` shows `host pads: Steam Controller (2026) triggers:` when the controller connects, `host pads: the game's triggers reach the Steam Controller (2026)'s grips` the first time a trigger is felt, and the 30 s line counts the trigger clicks, the readings with the trigger motors running (and their highest levels) and the readings in a vehicle. With `LARP_DS_TRIGGERS=0` or `LARP_DUALSENSE=0` the hook is not placed and the grips get the game's trigger rumble alone (`play.log` says so). The triggers themselves cannot push back: the controller has no adaptive triggers.

### The phone

The controller has no speaker, but its haptics can play sound. With `steam_phone` = `both` (the default) the sounds the game plays on a DualSense's speaker (effect route 6: the phone's ring, its apps' sounds and the like; section 2) are played by the controller and by the PC's speakers or headphones ("the TV" in section 2) as well; `tones` means the same. With `controller` the controller alone plays them, as a DualSense's speaker does on the PS5. Route 6 goes to the `Pad` group, as for a DualSense's speaker; for `both`, larp adds each of that group's frames to the main mix (group 0, where the Xbox build sends route 6) just before the main mix is output, so they are heard at the game's own level, a frame (5.3 ms) late at most. `steam_phone_volume` changes the controller's level only.

With `steam_phone_sound` = `audio` (the default) the controller plays the phone's sounds as they are, voices and the ring's tune included: its haptics take a stream of samples, which larp sends from a thread of its own. The group's sound (48 kHz) is cut below 150 Hz (the grips carry the rumble already) and above 2.9 kHz (an eighth-order low-pass, against aliasing: in test D14 the phone's ticks while calling, most of their sound between 4 and 8 kHz, came back at 3.3 to 3.5 kHz past the sixth-order 3.3 kHz one before it, as crackling), every sixth sample is kept (8 kHz), raised 19 dB (the phone's sounds are quiet: a sound at -19 dBFS comes to full scale; 24 dB was a very little too loud in test D13, 22 dB still a little too loud in D14) and held under -1 dBFS by a limiter that lets go over about 80 ms; `steam_phone_volume` 2 plays it 6 dB louder, 0.5 6 dB quieter. A stream begins at a sound, with 24 ms in hand, and ends after 0.3 s of quiet; the controller is sent a report of 31 samples every 3.875 ms, in 8-bit µ-law (G.711), the same on both sides; wired the controller would take 16-bit samples, over Bluetooth µ-law at 4 kHz (larp picks by the controller's USB product id; only the Puck has been tried). `steam_phone_rate` = `4000` sends µ-law at 4 kHz over the Puck too (half the reports; the sound only up to 1.45 kHz; steam-controller-live-haptics calls it clean on a busy radio), `8000` 8 kHz over Bluetooth; `auto` (the default) goes by the connection. Over the Puck the controller took a report every 4.0 ms at most (test D13), not every 3.875 ms, and a write waits until it has: so larp measures the time a report takes and takes the sound that much faster (one sample between two of the 48 kHz ones, so the pitch is kept if the controller plays the samples as they come; test D14 heard it in tune with the headphones), and a little faster or slower to keep about 30 ms in hand. Before that the stream fell behind, piled the sound up and cut 80 ms of it every 4.7 s of sound, each cut with a short report after it: the little crackling heard in D13. Only a hold of the thread or the controller that leaves 150 ms in hand is still cut back to 40 ms, fading across 4 ms. Before the first sound, larp turns the controller's PCM mode on (report `0x86`, actuator groups 2 and 5), and leaves it on until the controller goes or the stream stops; the samples are report `0x88`. These reports were found by the SteamHapticsPlayer project and its TritonLib (Pixel1011, Apache-2.0) and used by steam-controller-live-haptics (FamBoy32-dev, MIT); larp's code is its own, written from what they describe, and runs nothing of theirs. The sound follows the speakers by about 30 to 50 ms. `play.log` shows `the controller's PCM mode is on` (and whether its reports went out) at the first sound, `the phone's first sound went to the Steam Controller (2026)`, and every 30 s while it streamed `phone stream, last 30 s:` with the reports sent and written, the time the controller took a report and how much faster the sound is taken for it, the reports short of samples (the game's audio late), how often the stream was held up and went on from now, cuts after a long hold, the loudest level and how much the limiter worked.

With `steam_phone_sound` = `tones` the controller plays tones instead, as in tests D10 to D12: Steam's "identify" ping is made of the same tone reports. larp cuts the group's sound into 40 ms pieces and plays each as one tone in both grips, at the pitch of the note playing and at the piece's level. The ring is a tune over a bass and chords (the D11 recording: a bass on C, chords on C and G, the tune on F, E and G, about 260 to 530 Hz), each note struck with its fourth harmonic louder than itself; so larp does not take the loudest partial, which jumped between them. It looks at 85 ms around each piece (partials 12 Hz apart told apart), gives each partial a strength from its harmonics up to the eighth, and plays the note last struck (twice as strong as in the piece before and at least 0.4 of the strongest) while it is at least a quarter of the strongest, else the strongest; a note struck an octave or two from the one playing is the same note, and when the note playing fades, the next takes over once it is the strongest twice in a row. Every note is played in one octave, 500 to 1000 Hz (test D9 heard 440 Hz and up and felt 180 Hz more than heard it, and a note's octave is the least sure thing found), so the tune is kept and an octave slip is no jump. The level: a piece as strong as a tone peaking at -24 dBFS or louder plays at 0 dB, the loudest the tones are played at; below that each 2 dB quieter plays 1 dB quieter; one below -60 dBFS plays nothing; `steam_phone_volume` 2 plays them 6 dB louder (up to 0 dB), 0.5 6 dB quieter. Each tone is sent 40 ms after the last and asked to last 80 ms: in test D11 tones of 40 ms sent back to back fluttered, while tones of 80 ms sent every 40 ms sounded as smooth as one long tone, so a tone sent while one plays seems to take its place. The tones follow the sound by 80 to 120 ms (a piece is worked out once the next is in). They are the controller's own tone reports (0x83, an "LFO tone", as SDL's development branch defines them; SDL 3.4 cannot send them), which larp writes to the controller's HID device as SDL names it (`SDL_GetGamepadPath`), opened alongside SDL.

With `steam_phone` = `buzz` the sounds stay on the speakers, and while one plays the grips buzz like a phone on vibrate: from 0.3 s into the sound (the phone's short clicks and beeps do not buzz), 0.6 s on and 0.4 s off, the same in both grips, scaled by `steam_phone_volume` and `steam_rumble_strength`, and no longer than 20 s. larp sees these sounds through the stub that keeps route 6 for the DualSense speaker (the same hook, build `1.0.2.1`), which marks each update of such a sound; the buzz does not follow the sound itself. Route 6 also carries the phone's own app sounds (in the first test, dozens a minute while the phone was used, many of 0.4 to 0.9 s), and those buzz too when they last 0.3 s. `steam_phone` = `off` leaves the sounds on the speakers, and the grips still.

When the controller cannot take the stream or tones (SDL gives no device path for it, or its device does not open or takes no report), or ten reports in a row cannot be written, the sounds go back to the speakers alone and the grips buzz instead (with `audio`, a device whose output reports are shorter than 64 bytes gets tones). `play.log` shows `host pads: Steam Controller (2026) phone:` when the controller connects (tones, with the device's path, or the buzz, and why), `host pads: the phone's first tone went to the Steam Controller (2026)` with its pitch and gain, `haptics: the Pad group (the phone) is heard on the TV too` with the main mix's channels the first time a phone sound is added to it (with `both`), `host pads: a phone sound (route 6, the PS5's pad speaker) ended` with its length for the first 40 of them, and the 30 s line counts the phone sounds, the tones played and the loudest tone's gain. `LARP_PHONE_RECORD` set to a `.wav` path writes, with `audio`, the stream sent to the controller (16-bit at its rate, three minutes at most); with `tones`, the phone's sounds (only the pieces that are not silent, three minutes at most) and, beside it as `.csv`, a line per piece with its level, the note found and the tone sent; for working the tones out. The ignored test `print_the_notes_of_a_recording` (in `tones.rs`; `LARP_PHONE_WAV`, `LARP_PHONE_FROM`, `LARP_PHONE_PIECES`) prints the notes and tones larp makes of such a recording. With `LARP_DS_HAPTICS=0` or `LARP_DUALSENSE=0` the hook is not placed and the sounds stay on the speakers, the grips still (`play.log` says so).

### Limits

- Tried in the game: larp reading the controller with Steam quit (buttons, grips, trackpads), Steam's emulated pad (buttons, trackpads), and larp reading the controller in a game Steam started (buttons, rear buttons, gyro while aiming, trackpads, the trackpad's dead zone, its speed and aiming speed (0.5 / 0.4), the rumble spread over both grips, the haptic sounds in the grips, left and right told apart with `steam_haptics_width` 2). The game's rumble the same in both grips (`steam_rumble_mix` 1) with `steam_rumble_balance` -0.1 was tried too and felt right, but in test D13 the right grip still felt stronger, so the default became -0.2, and in D14 the right still felt too strong, so it is now -0.3 (not tried yet; in D14 the left grip was sent about 1.5 times the right's speed in vehicles, about the same on foot, where shooting's right-trigger effect goes to the right grip); all of this on one controller (a Puck, `28DE:1304`). The trigger effects in the grips and the R2 hold in vehicles (`steam_trigger_*`) were tried once: they worked, but driving rumbled too strongly at times, so the trigger motors now stay out of the grips in vehicles; that change has not been tried yet. The phone's buzz (now `steam_phone` = `buzz`) was tried once: route 6 also carries the phone's own app sounds, so it buzzed for most use of the phone, not only for a ring, and always alike. Tone reports written to the controller by a test script (a 440 Hz tone on each side, a sweep from 200 to 1600 Hz, a two-tone ring) were all heard and felt in both grips; the phone's tones in the game were tried twice: they came from the controller, the second time loud enough, but a ring's melody could barely be told and a long tone sounded rough, fluttering (both worked on since: the note finding and the 80 ms tones above, not tried yet). A test script found 80 ms tones sent every 40 ms as smooth as one long tone, and a short high tone sent while a long low one played did not end it. In test D12 the phone played on the controller and the headphones both (`both`), the headphones' level fine; the tones' tune came closer, but with wrong notes in it, and the controller could be a little louder. In test D13 the stream (`audio`) played the phone's own sound on the controller: the ring's melody could be told for sure, loud enough (a very little too loud: 2 dB less now), clear, no buzzing, keeping up with the headphones, with a very little crackling and popping; the log and the recording put that on the stream falling behind the controller's pace (fixed as above). In test D14 there was less crackling, some left while calling (the phone's ticks; the low-pass above, not tried yet), the tune was in tune with the headphones, still a little too loud (3 dB less now), and the grips' rumble worked as before after the phone; `play.log`'s 30 s line now gives each grip's mean speed while rumbling.
- Prompts already on screen change to the newly used device's names when the game next loads them (a screen opened again, the next hint).
- The Steam Controller (2015) and the Steam Deck: SDL reads them as pads; their extra controls are not read by larp. The Steam Deck's prompts use the same L1 / R1 names.

---

## 5. Native `mods\` Loader & Trainers (WorldSmith / Z-ROX / Kerosene)

Enhanced `larp.exe` loads `.dll` and `.asi` mods natively at startup — no `xinput1_4.dll` proxy needed:

1. Create a **`mods`** folder inside your `Larp\` folder (`Larp\mods\`).
2. Drop your trainer `.dll` or `.asi` (e.g., `worldsmith.dll`) into `Larp\mods\`.
3. **Z-ROX Controller Hold (`LARP_TRAINER=1`):** When `LARP_TRAINER=1` is set, `larp.exe` maps the shared Z-ROX memory page (`0x5A52_4F58_0000`) so navigating the Z-ROX menu on a gamepad pauses D-Pad / A / B / LB / RB inputs in-game automatically.
4. Set `$env:LARP_NO_MODS = '1'` if you want to temporarily boot with all mods disabled.
