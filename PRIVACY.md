# Privacy Policy for Pleochroma

Effective date: 16 November 2026

This policy covers the Pleochroma desktop application ("the app"), published by
suitable-name. The app is a gemstone faceting design and rendering program. It is open source
under the MIT License; its source code is at https://github.com/suitable-name/pleochroma.

## Summary

The app does not collect, sell or share your personal data. It has no user accounts, no
advertising, no analytics and no telemetry. Your designs, your design library and your settings
stay on your computer. The app connects to the internet only for the two purposes described
below, and only after you allow it or set it up yourself.

## Data stored on your computer

The app saves the following in your own user folders on your computer:

- your settings and preferences;
- your design library (a local database file) and the designs, renders, cutting instructions and
  other files you save or export;
- files you open or import, which the app reads from the locations you choose.

This data is never sent to us. You can delete it at any time by deleting those files or by
uninstalling the app.

## Network connections

**1. Checking for a new version (optional).** The app asks you whether it may check for updates.
If you allow it, it sends at most one request a day to GitHub's public API
(`api.github.com`) to read the version number of the latest Pleochroma release (and one more
whenever you press "Check Now" in Preferences). The request
contains no personal data. It carries the app's name and version (for example
`pleochroma-cut/0.7.2`), as GitHub requires. Like any internet request, it reveals your IP address
to GitHub, which processes it under the GitHub Privacy Statement
(https://docs.github.com/site-policy/privacy-policies/github-general-privacy-statement). Nothing is
downloaded or installed automatically. You can turn the check off in Preferences at any time.

**2. Remote rendering and remote libraries (optional, set up by you).** If you connect the app
to a render coordinator or worker, the app sends that machine what it needs for the job: the
design geometry, material, lighting and camera settings. It may also read or copy design library
entries from that machine. You choose and operate these machines yourself (for example your own
computers or servers). The connections use mutually authenticated, encrypted TLS. No data goes
to us or to any third party through this feature.

A coordinator that you set up in its own window (the Pleochroma worker program) announces itself
on your local network with mDNS (service type `_pleochroma._tcp`): its name, its network address
and port, the protocol version and a short tag derived from its certificate authority; no secret
is in it. A paired phone or desktop app uses this to locate the coordinator again after its address
changed, and saves the new address only after the coordinator proved with its certificate that it
is the one you paired with. Nothing goes beyond your local network.

The Android app's own permissions (including the camera, used only to scan a pairing QR code) are
described in the full policy at https://pleochroma.com/privacy.html.

The Android app writes a log file only when you switch the tracer log on in the developer
options, and it always keeps a one-line note of the graphics step in progress, which names no
design. It sends no logs anywhere on its own. Developer options can write a diagnostic log on
your device, and after a crash Android may keep a memory snapshot of the app. Both stay on the
device unless you choose to e-mail them; the e-mail is prepared in your mail app and you decide
whether to send it.

If you open a link in the app (the user manual, the release page or the project website), it
opens in your web browser, and that website's own privacy policy applies.

## Data we collect

None. We do not receive, store or process any personal data from your use of the app.

## Children

The app does not knowingly collect any data from anyone, including children under 13.

## Changes to this policy

If this policy changes, the new version will be published at the same address with a new
effective date.

## Contact

Questions about this policy: please open an issue at
https://github.com/suitable-name/pleochroma/issues.
