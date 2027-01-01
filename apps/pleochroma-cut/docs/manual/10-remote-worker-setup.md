# 10. Remote Rendering Setup

## What You Will Do

This chapter covers connecting the app to a *coordinator*: a program on another
computer that renders for this app (`pleochroma-worker serve`). Other computers,
its *workers*, can join it, and it renders on its own hardware too when it is
started with `--render`. You will get certificates, set up the coordinator, test
the connection, choose how results travel home (full data or final picture),
choose how many pictures a library batch keeps in flight on it, browse its
library, and troubleshoot a connection that has gone quiet.

The coordinator's operator sets it up with the instructions that come with the
worker program. The coordinator also has a window of its own, with a wizard,
pairing by QR code or link and remote administration (Chapter 30). The app connects to the coordinator's *viewer* port — 7878 unless
the operator chose another — never to the workers themselves.

The app talks to exactly one coordinator. If you have several render
machines, let them join it; it spreads the work over them. A single worker
program that renders by itself can stand in for a coordinator; the app treats
it the same.

## Update the App and Every Worker Together

The app and its workers must run the same release. For the Stone Shadow each
worker builds its own map: a Preview map for the live picture, a Final map for
everything else (exports, jobs, final images and batches); no map is sent. The
Tray Reflection travels as one number (the surface's head-on reflectance), and
each worker builds the mirror from the stone itself. A worker on another release
than the app is *refused* when the app connects, whatever is to be rendered;
the refusal reads `protocol version mismatch` and says the
viewer, coordinator and every worker must run the same release. After you update the app,
update every worker (and every coordinator that workers join) to the same release and restart
them, then use **Test Connection** to check each one.

Every worker must be on the same release as the app. The app sends the estimator with the scene
(Chapter 9, "Exit Collection"), and a worker renders with the estimator the app sends, never
with one of its own, so a picture shared between this computer and the workers is drawn with
one estimator.

## Why Render on Another Computer

Both Path-Traced and Ray-Traced pictures can be rendered by the coordinator. Ray-Traced
work carries its engine, AA count and Fire option with the resolved scene; tap ranges
travel as sample ranges and are never merged with Path-Traced samples. Display-only
Ray-Traced pictures are tone-mapped without the spectral denoiser. A coordinator of another
release is refused when the app connects; update the app, the coordinator and its workers together.

Rendering — especially a high-resolution export, or a live view with many
samples per pixel — is faster on a more powerful machine. A coordinator
lets this app use another computer on your network, or a render server, for
some or all of the rendering, while you keep working here.

![An export running with the Final Picture Only transfer, next to the load graphs of the computer that renders it.](../../../../assets/hybrid_remote_rendering.png)

## Certificates

A coordinator requires a certificate bundle: a folder containing exactly
three files — `ca.pem`, `client.pem`, `client.key`. This is exactly what
the certificate command of the worker program produces; you cannot
substitute other certificate files. There are two ways to get this folder
into the app.

### Option A: Enter the Folder Manually

If you already have a bundle folder (someone gave it to you, or you
generated it yourself on the coordinator's computer), type or paste its path into the
**Certificate bundle folder (ca.pem / client.pem / client.key)** field, or click **Browse...** to pick it
with a folder dialog.

### Option B: Redeem an Enrollment Token

If instead you have an *enrollment address* and a short-lived *token*
(starting `GW1-...`) from whoever manages the coordinator:

1. Choose **File > Remote Rendering...** to open the **Remote Coordinator**
   panel, then **Set Up Remote Coordinator** (or the edit icon of the one
   already configured).
2. Paste the enrollment address into **Enrollment address (host:port, from
   "cert issue-token")**.
3. Paste the token into **Token (GW1-...)**.
4. Click **Redeem**.

On success the certificate folder field fills in automatically.
Click **Save** to use the new certificates. **Cancel** or closing the panel
discards the new certificates. If you already had a coordinator configured,
its settings and certificates are kept until the new setup is saved.
Tokens work once and expire 180 seconds after issue. If a token is refused,
ask for a fresh one and try again.

**If you ever see a security warning during enrollment:** the message says that
the address did not present the certificate authority this token was issued for,
and that this is not an ordinary connection problem. Stop and do not
retry against a different address on your own judgment. This specific
message means the computer you reached is not the one your token was issued
for, which could mean a wrong address, or something intercepting the
connection. Confirm the correct address with whoever gave you the token
before trying again.

## Setting Up the Remote Coordinator

![The Remote Coordinator dialog with an endpoint entered.](../../../../assets/remote_coordinator.png)

**The quick way: a pairing link.** If the coordinator has a window, this needs no
address and no certificate folder. On the coordinator choose **Connect a computer**
(Chapter 30, "Pairing Another Computer") and copy the link it shows. In the app open
**File > Remote Rendering...**, which opens the **Remote Coordinator** dialog. Under
**Connect with a Pairing Link** paste the link into **Paste pairing link** and press
Enter or **Review**. Nothing connects yet: the dialog shows "Pair with *name*?" with the
coordinator's address, and, if a coordinator is already set up here, an amber line "This
replaces *the old one*". Click **Pair** to redeem the link and receive the
certificates, then click **Save** to start using that coordinator. **Cancel**
discards the link and any new certificates. The previous coordinator stays
configured if you cancel or saving fails. A link works once and expires after
three minutes. Both computers must be on the same network. A coordinator saved
through a pairing link is found again if its address changes. After a search,
the dialog can say `Studio PC moved to 192.168.1.40`.

**By hand.** Without a link, fill in the form in the **Remote Coordinator** panel:

- **Name** — a label for your own reference (e.g. "Office coordinator").
- **Address (host:port)** — the coordinator's viewer port, e.g.
  `render-server:7878`.
- The certificate folder (see above).

The Advanced interface has four more settings; the defaults suit most networks:

- **Live Transfer** — one choice for how the coordinator's share comes back while you look
  at the stone: **Progressive (Full Data)** streams improving previews,
  **Full Data, When Finished** waits for the finished samples, and **Final Picture
  (Denoised)** sends only finished, denoised frames. The **Compute** card of the
  **Render** tab shows it read-only.
- **Cadence (ms)** — how often the coordinator sends an updated preview during
  a live render (default 500ms; it may enforce a slower floor than
  you ask for).
- **Preview Scale** — Full, Half, Quarter (the default), or a custom
  percentage, for how large a preview image the coordinator streams back while
  you're actively moving the camera.
- **Export Transfer (Default)** — Full Data or Final Picture Only; the
  starting choice of the export dialog's and the tilt video's **Transfer**
  row (see below).

Click **Save**. The panel then shows the configured coordinator with **Test
Connection**, **Mirror Library to Local**, an edit icon and a remove
(**×**) button. Removing it asks first. It makes every render local again and deletes the
certificates this program received for it. A certificate folder of your own stays.

## Transfer: Full Data or Final Picture

How the coordinator's result travels back to you is a separate choice from
*where* the rendering happens. You choose it in the Advanced interface; in the
Simple interface the saved choice holds.

- **Full Data** (the default) — the coordinator sends raw radiance, and your own
  CPU/GPU keep contributing samples to the same image (Local + Remote).
  This works with every coordinator.
- **Final Picture Only** — the coordinator renders the whole image, tone-maps
  and (live view) denoises it itself — with the same denoiser and tone curve
  this app uses — and sends finished pictures: far less data over a slow home
  link. For a still export or tilt video (not the live view), your own CPU/GPU
  can still pitch in: **Final-Picture Exports: This Machine Renders a Share
  Too**, in the **Compute** card of the **Render** tab (on by default, grayed
  out while no coordinator is set up), has your computer trace a reserved tail
  of the sample budget alongside the coordinator — but only when that export's
  Compute choice is Local + Remote — and upload its share for the coordinator
  to fold in before tone-mapping. If your share doesn't arrive in time, the
  coordinator quietly renders that tail itself instead, so a slow or
  interrupted local machine never stalls or breaks the export. Every
  coordinator offers Final Picture Only, whether it renders itself or through
  joined workers. If the coordinator answers that it cannot, the app falls back to
  full data once, with a note, and does not ask it again until you
  reconnect or save it again.

What your own computer does, by transfer and compute choice:

| | Local Only | Local + Remote | Remote Only |
|---|---|---|---|
| **Full Data**, live view, still, video | your CPU/GPU only | your CPU/GPU and the coordinator add samples to one image | the coordinator alone; if it fails, the render fails |
| **Final Picture (Denoised)**, live view | not offered (no coordinator) | the coordinator's finished picture alone; your own CPU/GPU pause after the handoff | the same |
| **Final Picture Only**, still export or tilt video | not offered | the coordinator renders the image; with **Final-Picture Exports: This Machine Renders a Share Too** on, your computer traces a reserved tail; if the final picture fails, the image is rendered with full data | the coordinator alone; if the final picture fails, the export fails |

Two cases leave the Final Picture rows: a coordinator that answers that it cannot make a final
picture (a single worker program, for example) is asked once and the export uses full data instead, under either
choice; and a scene with an HDR map that cannot be sent to the coordinator is rendered with full data on this computer, with a note.

Either way the data is compressed losslessly on the wire when both sides
support it (they negotiate this themselves; there is nothing to set).

Where the choice lives:

- The export dialog and the tilt video section — a **Transfer** row (shown when a
  coordinator is available and the Compute choice includes it). Each exported
  PNG (or video frame) is written by this app, with the same color
  profile an all-local export would carry. If the final picture fails
  under Local + Remote, the image is rendered with full data instead; under
  Remote only it fails.
- **Live view** — the coordinator's **Live Transfer**, shown on the **Render** tab in the card
  **Compute**. With **Final Picture (Denoised)** the settled image is the coordinator's alone:
  your own GPU/CPU pause after the handoff (as with Remote only), because
  finished 8-bit frames cannot be combined with your own samples.

## Testing the Connection

Click **Test Connection**. While it runs, the button shows "Testing...".
On success you'll see something like "Compatible: CPU, 16 threads (protocol v‹number›)". The
first part says what renders: the processor or the graphics card of a
coordinator that renders on its own with `--render`, `coordinator (3 workers)`
once workers have joined, or "library only (no render capacity)" for a
coordinator that only shares its library (no joined workers and no `--render`
lane). The second part is the protocol version both sides speak; a worker of
another protocol version is refused with a message naming both versions. The "Last frame rendered by" line names
the coordinator the same way, and keeps up when workers join or leave it.
On failure, the message explains why — a TLS/certificate problem, a
connection failure, an invalid address, or that the coordinator cannot render
at all.

**A coordinator at capacity.** Every coordinator limits how many connections it
handles at once (`--max-connections`, default 64, a setting of its operator).
It still accepts a connection beyond that limit and at once sends back a clear
refusal, which shows up here as a failure message that names the capacity. This
is unrelated to a coordinator that goes silent (see "When the Coordinator Goes
Silent"): a capacity refusal is immediate and definitive, not a timeout. If you
see it, either wait for one of the existing connections to finish, or ask
whoever manages the coordinator to raise `--max-connections`.

A coordinator also caps the memory its in-progress jobs may use
(`--max-job-memory-mib`). A render refused for that reason reports
`coordinator busy` and is handled like any other failed remote request:
with Local + Remote it finishes on your own computer.

## Browsing the Coordinator's Library, and Mirroring It Locally

The panel's **Library** row switches between **Local** and **Remote**:

- **Remote** shows the coordinator's library in place of your own in the
  library panel (Chapter 2). A badge next to the status
  line always shows which library you're currently browsing.
- **Mirror Library to Local** pulls the coordinator's whole library
  into your own local one, with its own progress bar and a
  **Cancel Mirror** button while it runs.

While you browse the coordinator's library, a click on a design (or **Load Selected**,
Chapter 3) opens it in the editor the same as a local design: from its own
design files, or rebuilt from its angle table when it has none. You do not
need to mirror it locally first just to open it for editing. Mirroring to
local first is still worthwhile if you want an offline copy or plan to edit
the same design repeatedly without a network round trip each time.

## Library Batches on the Coordinator

The batch tools of the library — **Generate Previews** (one design, a filtered
set or the whole library), **Compute Tilt Curves** (Chapters 2 and 14) and
**Compute RI Ranges** (the Library menu) — send their work to the coordinator too,
whenever Live Compute is **Remote Only** or **Local + Remote**. A preview is
one small picture per view, and a tilt sweep or an RI range is one request per
design. The coordinator renders one of them in a fraction of
the time the request needs to travel there and back. So the app does not send
one and wait for the answer before the next: it keeps *several pictures in
flight on it at once*, each rendered whole by one of the
coordinator's machines, and writes each as it arrives.

How many is the setting **Remote Lanes for Batches** (Advanced interface) in the
**Remote Coordinator** dialog (1 to 32, default 4). It is saved the moment you change it
and read when a batch starts, so a batch already running keeps the count it
began with. A coordinator with several joined workers wants more lanes than
one with a single machine; beyond roughly one lane per worker slot a higher
number only queues pictures on the coordinator. If the coordinator fails
previews repeatedly, each lane waits a little longer before its next try, and
with **Local + Remote** your own computer renders what the coordinator could
not. For tilt curves and RI ranges all lanes share one record of how the
coordinator is doing. When all its workers are busy, the app asks again a
little later, and nothing counts as failed. When it fails 5 times in a row,
**Local + Remote** leaves it alone for 2 minutes while your own computer goes
on; **Remote Only** ends the batch and says why. What is finished stays, and
the next run goes on from there. With **Local Only**, no lane is used.

**Batched previews.** Against the coordinator, Generate
Previews does not send one picture per request. Each lane keeps one connection
open for the whole run and sends the pictures in requests of several at once
(both views of a design together). The coordinator tells the app, when the
connection opens, how many pictures it accepts outstanding at once on that
connection (its batch credits). The app keeps that many pictures out and
sends the next request the moment pictures come back, without waiting for the
rest of the current request, so the coordinator's graphics card always has work queued
instead of idling between pictures. The coordinator returns each finished picture as
soon as it is done (the same picture your own computer would have made), and the
app saves it as it arrives. **Pictures per Preview Request** (Advanced interface) in the same panel
sets the request size (1 to 32, default 10); a request never holds more pictures
than the coordinator has credits free, and carries whole designs. A single worker
program with a graphics card gets one lane unless you have set the count yourself,
because one connection already keeps its card busy; one that renders on its
processor keeps the default of 4. A coordinator spreads the pictures over its
render computers; it gets one lane too, unless you set the count. Tilt-curve and RI
range batches are not batched. With **Remote Only** the pictures on a lost connection are
sent once more. When the coordinator cannot be reached, Generate Previews ends, and its
summary says why and how many designs were not reached.

## Denoise and Sample Budget

One setting applies to all rendering on the coordinator:

- **Denoise Merged Image** — a toggle for whether the combined
  local+remote image gets denoised (grain removed) before display. With
  **Live Transfer** (Advanced interface) on **Final Picture (Denoised)** the coordinator
  denoises its pictures itself, the same way.

The live view's **Target Samples** (Chapter 9) is the one target for the
whole settled image. With **Local + Remote**, your computer and the
coordinator split that budget between them as they go — each takes the next
free batch of samples, so a fast coordinator simply does more of the work — and the image
is finished once the two together reach the target.

**HDR maps.** A scene lit by an HDR map renders on the coordinator when it
says that it supports HDR scenes: the app sends the map's file once (the
coordinator keeps a copy on disk and asks again only if it has lost it), and it
lights the stone with exactly the same map. A map that was not loaded from a
file is never sent; a `.hdr` file larger than 256 MiB is not loaded at all. If
the coordinator does not support HDR scenes (for example because its operator
has no working asset cache), the live view renders that scene on your own
computer (a one-time note says so), and exports do the same, so the whole image
is always lit by one map.

**One coordinator.** Sharing the work between several machines is its job: add
workers to the coordinator, not to this app. By
default the coordinator spreads exports over all its idle workers but keeps
the live view on a single lane for the quickest response; its operator can
change that.

## When the Coordinator Goes Silent

If the app sends work to the coordinator and gets no response at all —
not even a routine status update — for too long, you'll see a message
mentioning "the coordinator was silent for ‹time›". The wait allowed is 8 seconds for an
ordinary render already underway, or a more generous 30 seconds for the
very first response of a brand-new job (to allow for a slow warm-up on a
busy or newly started machine). A picture that is still arriving is not counted
as silence, as long as it comes faster than 256 KiB per second.

A coordinator that loses every worker able to finish a job reports "All
remote workers were lost"; the app treats that exactly like a silent
coordinator.

This does not necessarily mean anything is broken:

- With **Local + Remote** selected (Chapter 9), the app automatically
  finishes the job locally and tells you it happened, keeping every sample
  the coordinator had already completed.
- With **Remote Only** selected, the live view goes on rendering on this
  computer and says so once. It tries the coordinator again when you move the
  picture, at most once a minute while it does not answer. A still or a video
  sends the lost part again, up to 5 times
  in a row with growing pauses. Only then does it fail with the reason; switch
  to **Local + Remote** or **Local Only** and try again.

**What to check if this keeps happening:**

1. Is the coordinator's computer turned on and awake (not asleep/hibernating)?
2. Is it still reachable on your network (same network, VPN still
   connected, no firewall change)?
3. Is the coordinator program still running there?

Once the coordinator is reachable again, just retry — with
Local + Remote selected, the app will pick it back up on the next attempt
without any further configuration.

## Running the Coordinator or a Render Computer as a Linux Service

A coordinator or a render computer that stays on all the time should start by
itself at boot and run under its own user, not under your login. This section
sets that up on Linux, with systemd (most distributions) or OpenRC
(Gentoo). The templates are in the worker's folder
`apps/pleochroma-worker/packaging/`; its `README.md` lists every file and where
it goes. Run the commands as root, or put `sudo` in front of them.

The service runs the program with `--headless`, so it never opens a window. A
program built with the window needs that flag; without it the program prints a
deprecation warning. Use the flag in every command that a service runs.

### 1. Create the Service User and Its Folders

On most distributions:

```
useradd --system --user-group --home-dir /var/lib/pleochroma --shell /usr/sbin/nologin pleochroma
```

On Gentoo the login-less shell is `/sbin/nologin`:

```
useradd --system --user-group --home-dir /var/lib/pleochroma --shell /sbin/nologin pleochroma
```

Then make the folders. Only the service user may read them, because the
certificate authority's private key lives there:

```
install -d -o pleochroma -g pleochroma -m 0700 /var/lib/pleochroma
install -d -o pleochroma -g pleochroma -m 0700 /var/lib/pleochroma/pki
install -d -o pleochroma -g pleochroma -m 0700 /var/lib/pleochroma/worker-cert
```

Use `pki` on a coordinator and `worker-cert` on a render computer; a computer
that does both makes both. The coordinator keeps its design library
(`facet_diagrams.sqlite`, or the file you name with `--db`), its `jobs` folder and
its `asset-cache` folder next to the library, so put the library file into
`/var/lib/pleochroma` too and let the service user own it:

```
install -o pleochroma -g pleochroma -m 0600 facet_diagrams.sqlite /var/lib/pleochroma/
```

### 2. Install the Program

Copy the program you built (`cargo build -p pleochroma-worker --release`, with
`--features gpu` to render on a graphics card) to `/usr/local/bin`:

```
install -m 0755 pleochroma-worker /usr/local/bin/pleochroma-worker
```

A coordinator that does not render itself needs no `worker` feature. A render
computer (`join`) and a coordinator started with `--render` need it.

### 3. Set Up the Certificates as the Service User

Run the certificate commands as the service user, so every file belongs to it.
`-H` sets its home folder; the full paths make the starting folder irrelevant.

On a coordinator, create the certificate authority and the server certificate.
Give the server certificate every name or address that the app and the workers
will use:

```
sudo -H -u pleochroma pleochroma-worker --headless cert init --dir /var/lib/pleochroma/pki
sudo -H -u pleochroma pleochroma-worker --headless cert issue-server --dir /var/lib/pleochroma/pki --host render-server --ip 192.168.1.20
```

While the coordinator runs with TLS, it issues the server certificate again by
itself when the computer's network addresses change, so a new address from DHCP
does not need a new `issue-server`.

On a render computer, get a worker certificate once. On the coordinator,
request a token (see "Pairing a Phone or Another Computer", with
`--role worker` and `--admin-addr 127.0.0.1:7881`), then on the render computer
redeem it within 180 seconds:

```
sudo -H -u pleochroma pleochroma-worker --headless cert claim --token GW1-XXXXX-XXXXX-... --addr render-server:7881 --out /var/lib/pleochroma/worker-cert
```

Instead of a token you can copy a bundle made on the coordinator with
`cert issue-client --role worker`; its three files (`ca.pem`, `client.pem`,
`client.key`) go into `/var/lib/pleochroma/worker-cert`, owned by `pleochroma`.

### 4. Graphics Card Access

To render on a graphics card the service user needs the device files in
`/dev/dri`. Look at their groups, then add the user to them:

```
ls -l /dev/dri
usermod -aG video,render pleochroma
```

Some systems have only `video`; use the groups that `ls -l` shows. A service
reads its groups when it starts, so restart it after the change. The systemd
templates have the matching line `SupplementaryGroups=video render`, commented
out; remove the `#` if you use it. A program built without the `gpu` feature
needs none of this.

On a computer with an AMD graphics card the program switches on its workaround
for Mesa's RADV driver by itself (about 10 % slower, correct pictures), and
leaves NVIDIA and Intel cards alone. To force it on or off, uncomment the
`PLEOCHROMA_RADV_WORKAROUND` line in the template and set it to `on` or `off`.

### 5. Install and Start the Service

Edit the placeholders first: the address (`--bind` for a coordinator, the
coordinator's worker address for a render computer) and the certificate folders.
A coordinator uses the ports 7878 (viewers), 7879 (viewer enrollment), 7880
(joining workers) and 7881 (worker enrollment); open them in the firewall as
far as you need them. A render computer opens no port, because `join` dials out.

**systemd:**

```
cp pleochroma-coordinator.service /etc/systemd/system/
systemctl daemon-reload
systemctl enable --now pleochroma-coordinator
systemctl status pleochroma-coordinator
```

For a render computer use `pleochroma-worker.service` and the name
`pleochroma-worker`.

**OpenRC:**

```
install -m 0755 pleochroma-coordinator /etc/init.d/pleochroma-coordinator
install -m 0644 pleochroma-coordinator.confd /etc/conf.d/pleochroma-coordinator
rc-update add pleochroma-coordinator default
rc-service pleochroma-coordinator start
```

For a render computer use `pleochroma-worker` and `pleochroma-worker.confd`. In
OpenRC the arguments are in the file in `/etc/conf.d`, not in the init script.

When you stop the coordinator, it shuts down cleanly and exits with status 0. A
render computer's `join` has no shutdown step of its own: the stop signal ends
it at once. Both start again at boot, and a render computer reconnects by itself
when the coordinator restarts.

### 6. Read the Logs

systemd keeps them in the journal:

```
journalctl -u pleochroma-coordinator -f
```

OpenRC writes files into `/var/log/pleochroma/`: `coordinator.log` and
`coordinator.err` (`worker.log` and `worker.err` for a render computer).

```
tail -f /var/log/pleochroma/coordinator.log
```

The default level is `info`. For more detail set `RUST_LOG=debug` in the
template, as the commented line shows. The program also logs the addresses it
listens on, including the enrollment ports.

### Pairing a Phone or Another Computer

A server with a screen can show the coordinator window instead, which pairs by QR code
or link without any command line (Chapter 30). A server with no screen cannot show a
pairing window, so make a one-time token
with the command line, on the server itself, as the service user. The command
reads a secret file in the certificate folder that only that user can read, and
the coordinator accepts the request only from the same computer:

```
sudo -H -u pleochroma pleochroma-worker --headless cert issue-token --ca /var/lib/pleochroma/pki/ca.pem --admin-addr 127.0.0.1:7879 --name my-phone
```

The command prints a token that starts `GW1-`. It works once and for 180
seconds. In the app, redeem it as "Option B: Redeem an Enrollment Token" says:
the enrollment address is the server's own address with port 7879, for example
`render-server:7879`. For a render computer use `--role worker` and port 7881,
and redeem the token as shown in step 3.

To take a device's access away, delete its line from `allowlist-viewers.txt` (or
`allowlist-workers.txt`) in `/var/lib/pleochroma/pki`; no restart is needed.

### Updating

The app, the coordinator and every render computer must run the same version
(see "Update the App and Every Worker Together"). To update a computer:

1. stop the service (`systemctl stop pleochroma-coordinator` or
   `rc-service pleochroma-coordinator stop`);
2. replace the program (`install -m 0755 pleochroma-worker /usr/local/bin/pleochroma-worker`);
3. start the service (`systemctl start pleochroma-coordinator` or
   `rc-service pleochroma-coordinator start`).

Update the coordinator and its render computers together, then use **Test
Connection** in the app. A computer on another version is refused when it
connects.

## Next Steps

Continue to Chapter 30 for the coordinator's own window, its pairing and its remote
administration, to Chapter 11 for how the app saves your work and the file
formats it uses, or to Chapter 12 for a consolidated troubleshooting list.
