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
  The person on it is the demo build's, as on the page: no mint, no attest, no join, no fleet.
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

## Over the page, proposed (not the owner's word yet)

- **It keeps its flash**: the vault's file in the app's own storage, so a deck's arrangement and settings outlast the app's closing.
  The page forgets all of it; the same question is open for the page.
  What it keeps is sealed to nobody, and the app says nothing private belongs in it.
- **Real hardware where Android hands it to an app**: the camera, the sensors, the location, sound.
  Each is a driver of the host's own, as the page's `gpu` and `pointer` programs are, and none exists yet.

## Left out

- A hosted member of an identity (above).
- Being the home screen and launching the person's Android apps: decided after a first version exists.
- The Play Store: sideloaded first.
- The network and the mint, as the demo build has them off.

## Stages

0. The page's files under a native host on the developer's machine, no glass: the kernel boots, its programs start, its console is read.
1. The glass: the page's GPU service on a native GPU layer, in a window on the developer's machine.
2. The Android shell in Lumis's shape: the same host as a library, the SurfaceView, fingers into the page's pointer ring.
3. The flash kept (on the owner's answer); the host's drivers for sensors, location and the camera.
4. The package: the demo's files inside the APK, sideloaded; the app's own words on its first screen.

## State

- 2026-12-20: this document. Nothing is built.
  Stage 0 is being measured in scratch, in no repository.

## Open for the owner

- Whether the app keeps its flash.
- The WebAssembly runtime: wasmtime runs modules as a browser does (threads over a shared memory, one module linked against another's exports); toka is ferros's own compiler of WebAssembly but is built to make masked images for a device, not to host a page's modules. Stage 0 measures the first.
- The GPU layer: wgpu on Android's Vulkan is the candidate, and is not measured.
- The app's name and picture, and the key that signs the package (a new key, kept in the keys directory).
- Whether the app, unlike the page, gets the network.
