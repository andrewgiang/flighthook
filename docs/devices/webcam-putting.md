# Webcam Putting

**Status: Alpha** — a webcam above the putting mat becomes a putting launch
monitor: flighthook follows the ball in the camera's picture and sends each
putt's ball speed and launch direction. It is for launch monitors that read
putts poorly (the MLM2PRO, the Mevo+): they keep the full swings and chips,
the webcam takes the putts.

**There is no color or light calibration.** flighthook measures the mat's
color from every picture, takes a round thing that stands out from it and
lies still as the ball, and learns that ball's color on the spot, every time
a ball comes to rest. A different ball, a lamp switched on or the sun moving
needs no new setup. The scale comes from the ball's own size.

Its shots are putts: club `PT` and Putting mode whatever club is in play,
vertical launch 0, no spin.

## What you need

- A USB (UVC) webcam with an MJPEG mode. 60 frames per second or more is
  best; 30 works for short putts (see [Light and speed](#light-and-speed)).
- Windows or Linux. On macOS the card shows "cameras are not supported on
  this platform".
- The camera mounted **above the mat, looking straight down**, so that the
  mat fills most of the picture and the ball has room to roll: 50 cm or more
  of mat in view ahead of the ball.
- A ball that is not the mat's color. White on green, gray or blue works, and
  so do yellow, orange and pink.

## Setup

1. Settings > Devices, open the **+** after Launch monitors and pick
   **Webcam Putting**.
2. Pick the **Camera** (with one camera connected, "The only camera" is
   enough) and the **Target**: the side of the picture the putts roll
   toward.
3. **Save**. The card turns green (**CONNECTED**) once the camera is open.
4. On the output card of your simulator, set **Putting Monitor** to the
   Webcam Putting card (see [Routing](../outputs/open-connect.md#routing)),
   so that only its putts reach the simulator and a putt your launch monitor
   also sees is not sent twice.
5. Select the putter in the simulator (or pick Putting in flighthook's Shot
   Type), put a ball on the mat and wait for `ball` to read `ready`: putt.

A camera serves one card at a time: a camera that a Camera card records from
cannot also be the putting camera.

## How it reads a putt

- **Only in Putting mode.** While the mode is not Putting the card shows
  `ball` `waiting for putting mode`, is not ready and reads no pictures, so
  nothing that passes the camera during full swings is a shot.
- **A ball at rest arms it.** A ball that lies still for 0.4 s makes the card
  ready (`ball` `ready`), anywhere in the picture: there is no start zone to
  draw or to place the ball in.
- **The putt is that ball leaving its spot.** flighthook follows it for up to
  0.15 s, or until it leaves the picture, and sends the putt.
- A ball that rolls through the picture never lay still, so it is never a
  putt: a ball rolling back to you does nothing.

A stroke that is not a putt is not sent, and the card's `last_misread` says
why: slower than 0.5 mph (a nudge), faster than 25 mph, more than 40° off the
aim line, or seen moving in fewer than two pictures (it left the picture too
fast). Putt again.

## Light and speed

The card needs to see the ball in at least two pictures after the strike, and
a camera in low light exposes each picture for longer, which smears a moving
ball. The card says so once, with what to do:

- "the camera delivers N frames per second": below 60, fast putts may leave
  the picture too soon. Pick a smaller **Video mode** with a faster rate, or
  add light (many webcams halve their rate in the dark).
- "the moving ball is smeared (slow shutter)": add light over the mat.
- "the ball barely stands out from the mat": add light, or use a ball of
  another color.

Known limits (alpha): a putter head of the ball's color (a white or chrome
head with a white ball) passing over the ball's spot can hide the start of
the putt; and the mat must fill most of the picture.

## Settings

| Field | What it does |
| --- | --- |
| **Name** | The card's name in the UI and the logs. |
| **Camera** | The camera above the mat. "The only camera" (the default) uses whichever camera is connected; pick one when there are several. Changing it restarts the card. |
| **Video mode** | Auto (the default) takes the camera's fastest MJPEG mode at least 640 pixels wide, at its smallest size. Or one of the camera's modes. Changing it restarts the card. |
| **Target** | The side of the picture the putts roll toward: right (the default), left, top or bottom. It belongs to the room, not to the golfer's hand. |
| **Aim offset** | Degrees the target line is turned from that side, clockwise in the picture, -45 to 45: what a camera mounted askew is off by. If straight putts read 2° right, enter 2. |
| **Mirrored picture** | For a camera whose picture is mirrored. |
| **Scale** | Millimeters per pixel at the mat, 0.05 to 20. Blank (the default) measures it from the ball's size every time a ball comes to rest. Set it only when speeds read off: a length on the mat in mm, divided by its length in the picture in pixels. |
| **Camera timing** | Seconds from the putt's strike to the time the card dates it, 0 to 5, which places the cameras' clips (beta). Blank uses the default, 0 s: the card dates each putt at its strike. See [Setting the camera timing](cameras.md#setting-the-camera-timing). |

```toml
[webcam_putt.0]
name = "Webcam Putting"
# every key below is optional; shown with example values
camera = "/dev/v4l/by-id/usb-046d_HD_Pro_Webcam_C920_8A2B3C4D-video-index0"
mode = "640x480@60"     # default "auto"
aim = "up"              # right (default) | left | up | down
aim_offset_deg = -1.5   # -45 to 45
mirrored = true
mm_per_px = 1.1         # 0.05 to 20; leave out to measure from the ball
```

## Connection

While it opens the camera the card shows `phase` `connecting`, then
Connected with the camera's name and video mode. A camera that cannot be
opened is an alert saying why (none found, several found, not connected, in
use by another program or card) and a retry, 1 s after the first failed
attempt, growing to 15 s. When the camera is unplugged the card reconnects
by itself once it is back.

Telemetry: `camera`, `mode`, `fps` (frames per second achieved), `ball`
(`waiting for putting mode`, `none`, `seen` or `ready`), `scale` (mm per
pixel), `contrast` (how far the ball stands out from the mat; 1 is barely)
and `last_misread`.

## Trying it on a recording

`putting/examples/replay.rs` runs a recording of your mat through the same
tracker and prints what it saw, for checking a camera position or reporting
a misread:

```sh
ffmpeg -f v4l2 -input_format mjpeg -framerate 60 -i /dev/video0 -c copy putts.avi
cargo run --release -p flighthook-putting --example replay -- putts.avi --fps 60
```
