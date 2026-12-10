# Phone companion

A small web app for phones, served by the suite on the lab network. It follows a run and steps in; it is not a second copy of the tools. Runs are set up in each tool's own window (arming, limits, ramps, ROIs, jobs); the phone has no setup screens.

## Set it up

1. Suite, **Phone** tab: tick **Serve the phone app on this computer**.
2. Click **Pair a phone** and scan the code with the phone's camera (or open the address shown and type the six digits). The code works once, for five minutes.
3. On the phone, Share > **Add to Home Screen** (iPhone) or the Chrome install prompt (Android) to open it like an app.

First check that a phone on the lab Wi-Fi can open the address at all. Campus Wi-Fi often keeps phones away from wired lab computers. If it can't, put both on [Tailscale](https://tailscale.com) (free personal plan): the phone then uses the computer's Tailscale address, and `tailscale serve --bg 8790` gives it a real HTTPS address, which also allows home-screen install and system notifications. Check Georgia Tech's IT rules for VPN software on lab computers first.

## What a phone can do

| | Monitor (every paired phone) | Control (one phone, given at the desk) |
|---|---|---|
| Watch RF, FLIR ROI temps, printer, solves | yes | yes |
| STOP all / STOP RF / STOP printer (the tools' e-stops) | yes, no confirm | yes |
| RF off, cancel a clean, mark a FLIR event | yes | yes |
| RF on | no | only if the generator was armed at the desk; press and hold |
| Setpoint | no | inside the generator's own `max_forward_w` |
| Pause; resume and abort (confirm) | no | yes |
| Spit, clean (purge) | no | where the head already is; the printer refuses unless it's over the spittoon |
| Start or stop a FLIR recording | no | yes |

The phone never arms the generator, clears a fault, edits limits or presets, moves an axis (no "park first"), or uses the by-eye spittoon override.

## Safety

- The tools stay bound to 127.0.0.1. Only the suite's gateway listens on the network (port 8790), and it forwards a fixed list of calls to the same endpoints the desktop UIs use, so every refusal, limit, interlock and protection trip in the tools and hardware still applies.
- The phone's STOP depends on Wi-Fi. The physical e-stop and the generator's front panel remain the stops to rely on.
- **RF dead-man:** if the phone that turned RF on stops checking in for 15 s (Phone tab, 5 to 120 s), the suite turns RF off. Locking the phone or leaving the app counts as stopping, so keep the RF screen open while RF is on from the phone.
- Control lasts 10 to 120 minutes, one phone at a time, and ends early with **End control**. **Remove** unpairs a phone for good.
- Only lab-network addresses are served: private ranges, Tailscale (100.64/10), and the computer's own /16 (campus addresses are public). "Accept phones from any network" turns that off.
- Tokens are random per phone and stored hashed in `<app data>/RFAM Suite/companion.json`.
- Every phone action is logged with the phone's name in `logs/companion.log` (also in the diagnostics zip).

## Alerts

With the free ntfy app, set a topic URL (for example `https://ntfy.sh/` plus a long random name) in the Phone tab and subscribe to it on the phone. The suite sends short, data-free alerts: a tool finished, the RF generator tripped, or the dead-man turned RF off. While the phone app is open it also shows and vibrates for these.
