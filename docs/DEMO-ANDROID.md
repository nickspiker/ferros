# DEMO-ANDROID: ferros as an Android app, Zil (0)

ferros's demo build, running inside an ordinary Android app, for the devices whose bootloader cannot be unlocked.
It is the reverse of APK.md (Android apps on ferros): here Android is the host and ferros the guest.
The idea is Jeff's, as the owner told it on 2026-12-20: "what about building ferros into an apk like iDroid but don't do any apple shit, that way people with samsungs and other locked bootloaders can run ferros".
The owner, the same day: "sounds like that needs built and documented as to why it's a demo."

## Why it is a demo

An app is a guest, and ferros's promises are the promises of the thing underneath.
Under an app the thing underneath is still Android, so this build can show ferros and cannot be it.

- **Android still sees everything.**
  The maker's system and Google's run below the app, read its memory and its storage, see every touch and every frame.
  The front page's claim (the one program under the apps is yours) is false for this build, and the app says so on its own screen.
- **Nothing of the boot chain exists.**
  No seed, no ring, no restart thru the seed, no killswitch: the app's power control ends a process, and Android decides when the process lives.
- **No keys in registers.**
  ira and wairua live only in CPU registers on a device (KEY_REGISTERS.md); a guest's keys are bytes in memory its host can read.
- **No identity.**
  The owner, 2026-12-20: "def no Wateo and def not identity minting".
  The person on it is the demo build's, as on the page: its attest screen takes the handle as typed and opens the local vault for it (the demo attests since 2026-12-20, a243d8ea), and nothing is minted, joined or sent to a fleet.
  A real handle typed there is typed under Android, the same exposure Photon's Android app already has.
- **No radio of its own.**
  Android owns the modem, so no Wateo line.

### Why not a hosted member of a real identity

The owner, 2026-12-20: "I've played with the idea of having a hosted device but I feel like that's a bad call, not sure why tho."
The reasons given to him, to which he answered "Yup":

- A fleet is as private as its weakest member: what an identity syncs to a hosted member, Android and the maker can read.
- Android can act as the person, not only watch: its keyboard sees the handle typed, and anything with screen or input access can drive the app.
- App storage can be copied, so one device can run twice, which undoes what plates are for.
- It needs a second, weaker way to hold keys, and every later decision must then say what a hosted member may do.
- The honest version exists: Photon, Mahere and the owner's other apps already run on Android as Android apps, and say what they are.

So a person's real identity on an Android device is those apps' business, and this app carries none.

## What it is

The demo build's own files, under a native host in place of a browser.
The demo is the third build of the real kernel (production, development, demo; the owner, 2026-12-18): kernel/src built for WebAssembly over one machine seam, with the device's own programs built for WebAssembly beside it (tools/web-demo.sh).
A browser is one host for those files; this app is a second, and nothing of the OS is written again for it.

- **The seam is small.**
  As built on 2026-12-20 the kernel's module imports one shared memory and twelve functions from its host: the clock's ticks, a thread's start and end, the flash's read, write and sync, the civil time, random bytes, the console, the restart, a system component, and the glass's size and present.
  A core or a thread of a program is one more instance of that module over the one memory.
- **The host is what the page's four scripts are** (tools/web-kernel/host, 1049 lines): os.js (the memory, the cores, the panel), os-imports.js (the twelve functions), os-worker.js (a core or a thread), os-gpu.js (the GPU).
  Here they are Rust: a WebAssembly runtime for the first three, a native GPU layer for the fourth.
- **The GPU kernels are the page's.**
  The build already translates the display's and the wallpaper's kernels to WGSL; a native layer that takes WGSL runs them as they are.
- **The Android side is Lumis's shape** (lumis: a small Kotlin shell, the Rust core as one library thru JNI, the SurfaceView's window drawn from Rust, built by cargo-ndk with 16 KB page alignment).
  The owner measured Lumis at 60 frames a second on a Samsung and on a Pixel under Android (2026-12-20).

## Over the page

Decided by the owner, 2026-12-20, asked whether it keeps its flash ("Yes") and whether it gets the network ("Network also yes (demo should have it on too, otherwise mahere won't work)"):

- **It keeps its flash**: the vault's file in the app's own storage, so a deck's arrangement and settings outlast the app's closing.
  The page forgets all of it.
  What it keeps is sealed to nobody the hardware vouches for, and the app says nothing private belongs in it.
- **It has the network**, and so should the demo build on the page, which has it off today; the page's side is the page's session's to build.

Proposed, not his word yet:

- **Real hardware where Android hands it to an app**: the camera, the sensors, the location, sound.
  Each is a driver of the host's own, as the page's `gpu` and `pointer` programs are, and none exists yet.

## The package

- **Its picture is the ferros mark** (the owner, 2026-12-20: "picture, ferros logo, easy"; web/logo.svg).
- **Its signing key is its own**, made 2026-12-20 on his word ("Keys, generate one and throw it in Code/keys"): the keys directory's `ferros-demo-android.p12` with its `.pass` beside it, as that directory keeps its other Android keys; ECDSA on P-256, alias `ferros-demo`.
  Its certificate's SHA-256 is B6:B2:13:B4:E3:74:35:A2:A7:0E:6B:66:31:0A:30:42:DF:D8:8D:96:49:D4:B4:2C:97:7D:60:CE:05:98:88:65.
  It is not the key the owner's other Android apps share, so this app shares no sign-in or device id with them, which a demo should not.

## Left out

- A hosted member of an identity (above).
- Being the home screen and launching the person's Android apps: decided after a first version exists.
- The Play Store: sideloaded first.
- The mint, which the demo build has off.

## Stages

0. The page's files under a native host on the developer's machine, no glass: the kernel boots, its programs start, its console is read.
1. The glass: the page's GPU service on a native GPU layer, in a window on the developer's machine.
2. The Android shell in Lumis's shape: the same host as a library, the SurfaceView, fingers into the page's pointer ring.
3. The flash kept (on the owner's answer); the host's drivers for sensors, location and the camera.
4. The package: the demo's files inside the APK, sideloaded; the app's own words on its first screen.

## State

- 2026-12-20: this document. Nothing is built in the repository.
- **Stage 0, measured 2026-12-20 in scratch (no repository): yes.**
  The page's files, byte for byte (the build named 54dfd538aa651c58), boot under a Rust host of 569 lines on wasmtime 51.0.2, on the developer's machine (x86_64 Linux, 32 cores), four runs, no trap in any.
  - The kernel says "ferros: the demo build, on a page", opens its vault and reaches "boot done; the service loop".
    Seven programs start (vault, gpu, pointer, init, touch, display, ahau), 56 program threads beside the 8 cores.
    The display draws the attest screen on the cores (the status circles, the mark, "This device is unbound. Present an identity to bind it to.", the keyboard), read out of the memory as a picture 672 by 1344, and ahau waits for a handle; nobody typed one, so the deck and the pucks were not reached.
  - The display's first frame comes 4.6 s after the cores start; the kernel's module compiles in 1.27 s and the seven programs in 4.8 s together, in parallel.
    584 MB resident, 9.5 GB of addresses, a flash of 33 MB.
  - wasmtime refused nothing the files need: a shared memory of 3840 MiB, atomic waits, an instance of the kernel a thread over the one memory, a program's module linked against that instance's exports.
    It needs shared memory switched on, calls its threads support second tier, and its runtime compiles one C file of 60 lines thru the cc crate.
    A thread's end, which the page does by throwing, is an error returned from the host's call.
  - The same host builds for aarch64-linux-android with cargo-ndk and the 16 KB page flag (41 s, 8.6 MB stripped). It has run on no device.
  - Seen, not explained: at rest the touch server takes 0.68 of a core, 136 million register reads in 25 s, polling a controller a page does not have. Not measured on the page itself.
  - Not measured: Cranelift's compile time on a device, or compiling the modules at build time so the app carries no compiler.
- **Stage 1, measured 2026-12-20 in scratch (no repository): yes, on a desktop card.**
  The page's GPU service runs on wgpu 31.0.1 over Vulkan with the same page build unchanged (an AMD Radeon RX 6500 XT under Mesa's driver, a Ryzen 9 5950X; the glass 672 by 1344, drawn to a picture, no window).
  The host is 1760 lines of Rust with it (937 the GPU's).
  - A handle typed by scripted taps passes the attest screen, the stower stows the pucks, and the deck is composed by the build's own shaders: eleven circles, the status row, the wallpaper wallgen made. Looked at, and right but for one grey circle (the icon decoder refused a piece of Tide's icon; not followed).
    The attest screen from the GPU differs from stage 0's from the cores by a mean of 0.03 in 255.
  - wgpu's shader compiler takes all eight of the build's WGSL files as built, and all eight that wallgen hands over as it runs (the largest, 1.08 MB, in 0.7 to 1.1 s).
  - A job while the deck pans: 4.4 ms median, 9.6 ms worst of 1240; about 4 ns a pixel, 8.6 ms median on a glass 1008 by 2016.
    At rest the deck runs no GPU job at all, only the present (0.13 to 0.23 ms).
    The first job after boot sends 20 MiB and takes 41 to 44 ms.
  - The pan shows about 51 frames a second whatever the panel offers, and it is not the GPU: jobs come 19 ms apart with 4.5 ms and 8.5 ms jobs alike, while the touch server takes 98% of a core with a finger down and the map says "stall 50 ms (touch read 17 ms ...)". Not followed; the programs are the page's.
  - From the cores' start: the first frame at 4.5 to 4.8 s, the deck's first frame on the GPU at 7.2 to 7.9 s, the wallpaper at 10.7 to 11.2 s, with the kernel's module compiled in 1.25 s before that.
  - At rest on the deck: 59 to 60% of one core, the touch server 54.6% of it, 1176 to 1214 MiB resident.
  - **The limits are the open risk.** The page binds whole windows of the memory as storage buffers: at the deck six buffers of 640 MiB together, the display's block 256 MiB in one binding.
    Under WebGPU's default limits (a 128 MiB storage binding) every compose job is refused and nothing is drawn; this card allows 2047 MiB.
    What a Samsung's or a Pixel's GPU allows is not measured; the host prints it in its first lines on any device.
  - wgpu's tree compiles no C or C++. With it the host still builds for aarch64-linux-android (13.2 MB stripped, 16 KB aligned) and has run on no device.

## Open for the owner

The owner, 2026-12-20, of the first two: "I'll tell you when we get stats."
Stage 0's and stage 1's numbers are above, both from a desktop; a device's GPU limits and speed are the numbers still missing.

- The WebAssembly runtime: wasmtime runs modules as a browser does (threads over a shared memory, one module linked against another's exports); toka is ferros's own compiler of WebAssembly but is built to make masked images for a device, not to host a page's modules. Stage 0 ran on wasmtime (above); toka is not tried.
- The GPU layer: wgpu ran the page's GPU service on a desktop's Vulkan (above); on Android's it is not measured.
- The app's name and its Android package name.
- Whether the host's own drivers for the camera, the sensors and the location are wanted.
