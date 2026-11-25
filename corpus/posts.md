---
title: Running an Ace Of Spades server inside a Docker container
description: My experience with running an Ace Of Spades server inside a Docker container
author: skver
tags: ["#aos", "#docker", "#piqueserver"]
date: 2023-08-18 16:57
---

<script context="module">
  import Image from "#lib/components/image.svelte";
</script>

I've recently decided to host an Ace Of Spades server for me and my friends. I've chosen [piqueserver](https://www.piqueserver.org/)
as the server software, because it's the most popular one, and it's written in Python, which I kinda dislike. I've also decided to
run it inside a Docker container, because I'm a big fan of Docker, and since I'm running it on my home server, which is using TrueNAS,
I can easily manage the container from the web UI.

## The pains of running piqueserver in Docker

I've started with the official [Docker image](https://hub.docker.com/r/piqueserver/piqueserver), but I've quickly realized that it's kind of faulty.
The image is based on Alpine Linux, which is a very minimal Linux distribution, but the image isn't copying the latest config files, which are needed to run the server. I've solved this via running the `piqueserver --copy-config` command, and copying its output to the mounted volume of the container.

### The outcome

The server runs quite well, and I'm happy with it. I've also added some scripts (aka. plugins) to the server, which are also working well.
There are some default scripts that come with piqueserver, but I've also added some custom ones that I've recieved from a user who joined my server.
I've also created a script that scrapes a map listing [website](https://aos.party) for maps, and downloads them to the server.
So theoretically, I have every single map that was ever created for Ace Of Spades. (I'm not sure if that's true, but I have a lot of maps over 1000 to be exact)

Here's a screenshot of the server running, completely full:

<Image src="/blog/posts/1/2023-08-15_22-45.png" alt="An image of the server's webui" />
---
title: RG35XX Retro Gaming Console Experience
description: Stock firmware & experiencing with MinUI, GarlicOS
author: skver
tags: ["#retro", "#gaming", "#handhelds"]
date: 2023-10-05 09:00
---

<script context="module">
  import Image from "#lib/components/image.svelte";
</script>

I've recently bought a RG35XX handheld console, and I've been playing with it for a while now. I've tried out the stock firmware, and I've also tried out some custom firmwares, like MinUI and GarlicOS.

## Packaging

The packaging is quite nice, it's a simple cardboard box, with a nice design on it. It's not the best packaging I've ever seen, but it's not bad either.
It's kinda trying to mimick the iPhone packaging, but it's not as good as that. It's still a nice packaging, and it's not bad at all.
In the packaging you'll find the console itself, a USB-C cable, a user manual, and I also got a screen protector which is quite bad since the console's screen is curved, and the screen protector is not.

## The console

My console was a 64GB model with the transparent purple case. The stock SD card had a lot of games on it, but I've decided to ditch it, and use my own SD card.
I also have heard that the stock SD card is quite terrible in quality and it could randomly corrupt itself, so I've decided to not use it at all.

Firstly I tried flashing the stock firmware to my SD card, but it didn't work, so I've decided to try out the stock SD card to see if it's working, and it did.
It ran games quite well, but I've decided to try out some custom firmwares, so I've flashed MinUI to my SD card.

## Stock & GarlicOS Image

It came with a dualbootable image preloaded on the SD card, which had the stock firmware, and GarlicOS. Both felt quite bootleg and unpolished, but they worked.
GarlicOS is a custom firmware that's based on the stock firmware, but it has a lot of improvements, like a better UI, and a lot of emulators preinstalled.
Tried installing some themes, they kinda broke the UI, but it was still usable.

## Painful flashing

Flashing MinUI was quite painful, firstly since I didn't have a spare 64GB SD card, I had to use my 32GB one and because of that I had to use the image provided by MinUI which had 0 games/emulators on it.

I've tried flashing the image with Etcher, but it didn't work since electron 18 is EOL, then tried using RPI-Imager, didn't work, so I've tried flashing it with dd, and it worked, but it was quite slow, and I had to wait for a long time.

## MinUI

MinUI is awesome! It's another custom firmware, but it's quite different from GarlicOS. It's meant to be installed on the original SD card, but the folder structure is quite different from the stock firmware, so I had to move some files around to make it work.
Probably the most polished custom firmware I've tried, and it runs quite well.

There's also custom apps for it, like a file manager, and a screenshot daemon, which is quite nice. I tried getting prdoom to work, but it didn't work, I also tried getting tyrquake to work, but it didn't work either. I couldn't debug it since it doesn't show any error messages, and I couldn't find anything in the logs either. The error was something regarding an invalid pointer. Oh and there's also a terminal emulator, but it's quite small, and it's not really usable.

<Image src="/blog/posts/2/ChronoTrigger.jpg" alt="An image of the console running ChronoTrigger on MinUI" />

## Conclusion

I'm quite happy with the console, and I'm happy with the custom firmwares too. I'm probably going to stick with MinUI, since it's the most polished one, and it's the most stable one too.

Here's a screenshot of the console running MinUI:
<Image src="/blog/posts/2/MinUI.png" alt="An image of the console running MinUI" />
---
title: Running Windows 2000 On "Modern" Hardware
description: Installing Windows 2000 on a somewhat modern PC
author: skver
tags: ["#retro", "#win2k"]
date: 2024-06-11 23:34
---

<script context="module">
  import Image from "#lib/components/image.svelte";
</script>

I've recently tried to install Windows 2000 on a somewhat modern PC, here's how it went.
First, I've been wondering how would it run in QEMU, so I've tried that first, it was awful.
Windows 2000 doesn't support modern ACPI and it doesn't have a backported ACPI 7777 like Windows XP has, so I tried i440fx, but with i440fx we don't really have PCI-E support so no GPU passthrough. Then I realized the BSOD I was getting was actually related to it not finding the source files.

## The ISO

There were a couple of options, [Qashqai's ISO](http://mrqash.blogspot.com/2021/12/ysiwin2kpror3iso.html?m=1), fully updated ISO from [Archive.org](https://archive.org/details/win2ksp5), and the original ISO. For anyone trying to do the same thing I'd recommend Qashqai's ISO, it's the most stable one, and has everything you need for a somewhat usable Windows 2000 experience on a "modern" PC.

## Down the rabbit hole

I've found out that BlackWingCat backported a driver for [Intel Storage Matrix](https://win2k.org/blog/2009/04/17/813816/) which is great since QEMU can emulate an ICH9 chipset.
Then it still was BSOD-ing because of course it doesn't support the ACPI that QEMU provides. Well then, I installed it using "Standard PC" which is the ACPI-less mode, and it worked, albeit with only one core available.

Fortunately this BlackWingCat guy also made a lot of patches for Windows 2000, so I've installed those as well, and now I have a somewhat usable Windows 2000 VM. And I have proper GPU passthrough as well, since he also backported the NVIDIA drivers for my GTX 750 thankfully.

You can also get the Extended Kernel from [here](https://win2k.org/blog/2010/12/02/1299806/) which is a must-have for a somewhat usable Windows 2000 experience.

Be sure to grab [wlutool](http://blog.livedoor.jp/blackwingcat/archives/1995327.html) as well, it helps to install BlackWingCat's newer updates/patches.

<Image src="/blog/posts/3/desktop.jpg" alt="Windows 2000 Running in a KVM" />

## Real hardware

I was wondering if I could get it working on my old AMD FX system, firstly Qashqai's ISO didn't work, so I've added [these](https://winraid.level1techs.com/t/guide-integration-of-amds-ahci-raid-drivers-into-a-winxp-w2k3-cd/32098) "Windows XP" drivers, which works quite well on my ASUS M5A97 Evo R2.0 board with the AMD 970 chipset.

Since I put the GTX 750 into the system this install also needed [BlackWingCat's Extended Core](https://win2k.org/blog/2010/12/02/1299806/), which was below the Extended Kernel install files. Oh here's BlackWingCat's [nvidia driver](https://win2k.org/blog/2010/03/13/1114373/) too.

Here's the specs of the system running Windows 2000:

```
AMD FX-8350
ASUS M5A97 Evo R2.0
16GB DDR3 (random sticks)
NVIDIA GTX 750
1x 500GB HDD
```

## The experience

There's literally no browser for this OS without the Extended Kernel, which makes the latest MyPal somewhat usable, but it crashes for some reason on bare metal with ACPI enabled. There's also Supermium but that doesn't work yet on Windows 2000.

Steam, Discord or VSCode doesn't work either, well obviously it wont, all of them use APIs that Windows 2000 doesn't have and they are web-based, so :^). I got some games working, like Fate Stay/Night, and some classics like Crysis and BIG RIGS OVER THE ROAD RACING (heh), and they run quite well.

THERE'S ALSO DISCORD (somewhat), it's called [DiscordMessenger](https://github.com/DiscordMessenger/dm), it's a Discord client for older versions of Windows, written in pure C++.

Oh btw, I killed my FX-8350 it seems, it's not booting anymore, so I've put in an FX-4100, which is quite a downgrade, but it alteast boots.

Here's a picture again:

<Image src="/blog/posts/3/gaming.png" alt="Windows 2000 Running on an AMD FX System" />
---
title: Training a model to find one specific moment in long audio
description: Trying to detect a rare event in long recordings, first with an LLM and then with a small audio model
author: skver
tags: ["#ml", "#audio", "#whisper"]
date: 2026-11-11 15:29
---

<script context="module">
  import Image from "#lib/components/image.svelte";
</script>

I've been working on Kanade, my audio player, for a while now and I wanted it to put a marker on one specific kind of moment in long tracks, so I can jump straight to it. There's no model for that, so I decided to make one. The moment is rare, it only happens a few times in a long track.

## The lazy way

Firstly I tried the lazy way. Most of my tracks have a Whisper transcript, so I gave the subtitles to gemma 26B (running on llama.cpp on my V100 server) and asked it where the moment happens.

Asking about each subtitle line on its own was awful, it just matched on one word and ignored everything around it. What worked was giving it big overlapping chunks, asking for whole scenes, and running it a few times with different chunk sizes, then only keeping what most of the runs agreed on. Prompt rules were quite fragile too, adding one sentence fixed one false positive and broke a correct answer somewhere else, so I moved the rules into code instead. Oh and even at temperature 0 the server isn't deterministic when it runs multiple slots, so the same track could move a result by a few seconds between runs. Fun.

It ended up at about `62%` precision and `57%` recall compared to the tracks I labelled by hand. Not great, and it can't hear anything, if the moment has no words in the transcript it just doesn't exist for it.

## Just listen to it

So I went with the audio instead. I took the Whisper encoder and WavLM, froze both of them, and trained a tiny head on top of their outputs that says "is the moment here" for every half second. The peaks of that are the candidates. The labels are mine, I listened to tracks and wrote the times down.

The first results were bad. With `12` tracks the right answer was in the top 3 peaks `6` times out of `22`. With `36` tracks it was `36%`. Putting it together with the LLM helped, so in the end it's a shortlist from both of them.

## Tuning did nothing

I tried a lot of knobs. Window size, how far the model can look around, positive weights, number of steps, mixing encoder layers, hard negatives, a position prior. All of it was within noise. Other encoders were no use either (AST and CLAP added nothing). The only thing that did something was using WavLM and Whisper together, each of them alone was a bit worse, so the model uses both. At some point I wrote "hyperparameters are exhausted" in my notes and stopped, since the only things left were more labels and better features.

<Image src="/blog/posts/audio-event-detector/tuning-noise.svg" alt="Dot chart of eleven configurations: all land between 23 and 26 hits out of 52, inside the noise band around 24, except training for 2000 steps which gets 20." />

## My numbers were lies

My first cross validation said `64%`. It was too good to be true, of course. I was holding out one track at a time, but the same creators (so the same voices) were in the training set, which is kinda cheating. Holding out a whole creator at a time dropped it to `52%`.

Then I realized a lot of my labels came from labelling sessions where I only checked what the model suggested, so the moments it could hear were more likely to end up in my labels. So I made blind test sets, tracks from creators I didn't have, and listened to the whole thing first without looking at any model output. On the first one the audio model alone scored `47%`. Heh.

<Image src="/blog/posts/audio-event-detector/honest-numbers.svg" alt="Bar chart: the right answer in the top 3 peaks was 64% in the first cross-validation, 58% with the deployed cutoff, 52% when holding out whole creators and 47% on the blind test." />

A blind set only works once though, after I scored it I put it in the training data and made a new one for the next test. Over three of those tests together the shortlist found `31` of `43` moments, which is `72%`. That's the number I trust.

## What actually helped

Stretching how much audio the model looks at around each moment, to about a minute on each side, was the biggest win, a few points.

<Image src="/blog/posts/audio-event-detector/context-window.svg" alt="Bar chart: with the wider context the share of events found at 1, 1.5 and 2 markers per track went from 54, 72 and 79 percent to 61, 75 and 82 percent." />

More labels helps too, but the curve goes flat quickly, the last quarter of my labels gave me about one point. Some tracks come with a log made by the creator with the times in it, so I parsed those as free labels. They agree with mine, and gave about two more points.

<Image src="/blog/posts/audio-event-detector/learning-curve.svg" alt="Line chart: the score rises from about 62% with a quarter of the labels to 67%, 68% and 69% with half, three quarters and all of them." />

I also stopped comparing models at a fixed score cutoff. Training for longer moved the cutoff all over the place without changing the ranking (`0.74` to `0.21` for the same number of markers), so now I compare at a fixed number of markers per track.

The LLM is still in there, but only as a filter. Asking it for the time is worse than the audio peak (`12` seconds off compared to `2`), but as a yes/no it cuts around `38%` of the false candidates and only loses `2%` of the real ones.

## Conclusion

The current model is five seeds in one file, trained on `377` tracks, about `31MB` in total. On a fresh batch of `14` moments it had never seen it found `13`, with one false marker.

It still fails on quiet ones, and on moments that sound like the event but aren't, those get scores of `0.96` or higher so the score doesn't really tell real from fake. Plain talking tracks can fool it too.

The biggest lesson is that labels beat tuning, and not to trust a test set that your own model helped create.
---
title: Managing an iPod without iTunes
description: How I wrote gopod, a Go library manager for my iPod Classic, and what a real device taught me about its database
author: skver
tags: ["#ipod", "#go", "#reverse-engineering"]
date: 2026-10-21 01:07
---

I have a 2009 `160GB` iPod Classic, and the official way to put music on it is iTunes (or whatever Apple Music replaced it with), which I don't really want to run just to see what's on my own device. There's libgpod and gtkpod on Linux, but I wanted one tool that also runs on macOS and Windows, so I decided to write my own, a library manager in Go called gopod. It has a CLI first and a desktop app on top of it, and I built it together with Claude Code, going back and forth with a real iPod plugged in.

I started on 16 September and it's `317` commits over five weeks now. The first day was the funniest one, `17` commits: scaffold, detect the iPod, parse its database, implement the checksum, a local SQLite library, mounting, album art parsing, and by the end of the day it could change a song's rating on the real device.

## What's on the iPod

The iPod keeps its whole library in one binary file, `iTunesDB`, which is a tree of chunks (`mhbd` at the top, then `mhsd` sections, tracks are `mhit`, strings are `mhod`, and so on). Every chunk starts with a tag, a header length and a total length, so you can always skip what you don't understand. There's no spec for it anymore, the old iPodLinux wiki is gone, so libgpod's source is basically the documentation. I read it and wrote my own parser and writer from scratch in Go, I didn't copy any of it, libgpod is GPL.

Finding out which iPod you even have was already a small adventure. The device has a `SysInfoExtended` file that looks like an XML plist, but it isn't valid, some sections have `<key>` tags directly inside an `<array>` without a `<dict>`. A proper plist library just gives up on it. I thought it was corruption, so I asked libgpod's own tool to fetch a fresh copy straight from the firmware, and it has the exact same broken structure, so that's just how the iPod does it. I ended up pulling the few values I need out with a regexp.

## The checksum that isn't DRM

If you write a new `iTunesDB` yourself, the iPod Classic refuses it with "this database wasn't written by a trusted computer". That's not DRM, it's an integrity check, a checksum over the whole file that the firmware verifies, and it's called hash58 on this model. Which one a device needs isn't decided by the model, it's a field in `SysInfoExtended` (`DBVersion`), and my 2009 Classic still uses the oldest one.

hash58 is a pure function of the device's GUID and the file, so no secret is needed, and one fun detail is that it borrows the standard AES substitution tables as arbitrary lookup tables without doing AES anywhere. I implemented it from scratch and checked it against the real thing: I took the checksum that was already stored in my iPod's database (written by whatever synced it last), ran my code over the same file, and got an exact `20` byte match. Then the real test, the iPod accepted a database that gopod had signed.

I want to be clear about what this is. Nothing about audio protection is touched, it's only about being able to edit the database of your own device without iTunes, and iTunes does its own authorization check every time you connect anyway.

## The bugs a real iPod finds for you

Whenever I only trusted the docs, I got it wrong, and a real device told me. A few of my favorites:

- I had two kinds of "3, 4, 5" numbers mixed up. The `DBVersion` in `SysInfoExtended` says which algorithm the device needs (`3` for hash58, `4` for hash72), but the database header has its own field for which algorithm signed that file, and there hash58 is `1`. I had used the first set of numbers for the second thing, and everything I signed was subtly wrong. The real iPod's file said `1` where I expected `3`, and that's how I caught it.
- My parser kept missing whole sections. To find a child chunk I scanned forward from the parent's start, which sees the parent's own tag first, doesn't match, and skips by the parent's entire length, straight past everything. The scan has to start right after the parent's header.
- Album art silently never showed up, even though the artwork database and the link were byte for byte right. The culprit was a "has artwork" byte that isn't a boolean: `1` is true, `2` is false, and `0` means neither, so the cover is never displayed.
- For days I wrote `1` in a "checked" byte of every track, because that sounds like what a checked track should have. I only found out when I compared with what iTunes wrote on all `1,709` tracks of my own library, it writes `0` on every single one, so `1` was the odd state.

## Gapless playback, by ear

My favorite one is gapless playback. iTunes stores the encoder delay and padding in every track so the iPod can trim them and join songs without a gap. For AAC files I found out these numbers are exactly the ones in the file's own `iTunSMPB` tag, and matched them field for field against my real tracks. For MP3s it's the LAME header, with a few odd rules (the end padding is the tag's value plus one frame, for example).

Then I did listening tests on the real iPod, since numbers can't tell you if it sounds right. A continuous `440 Hz` tone cut exactly in two halves and encoded as an MP3 pair: without the fields there was an audible pause of almost a second, with them it was a tiny hiccup of about a millisecond. I also tried adding the decoder's delay on top, as one theory said, and it sounded exactly the same, so I left that theory out.

## What it became

It didn't stay a small tool. gopod can add and remove tracks (transcoding to AAC if the iPod can't play the format), fetch missing covers from the internet, pull music back off the device, count the plays and ratings the iPod records by itself, sync with Last.fm, run as a background daemon with a tray icon, and it has a desktop app for all of that. It also learned to restore an iPod's firmware from DFU mode without iTunes, to [make Genius playlists](/blog/posts/ipod-genius), and it manages the iPod nano 5G, which has a completely different database and [a signature with a secret](/blog/posts/ipod-nano-signature).

If I had to pick the lesson, it's to compare against what the real thing wrote, not against what you think it should write. Every time I did that I found a bug, and every time I just read the docs I made one.
---
title: Teaching an iPod Classic to make Genius playlists
description: Working out how the iPod's Genius button stores its data, and making it play playlists built from my own music instead of Apple's
author: skver
tags: ["#ipod", "#reverse-engineering", "#music"]
date: 2026-09-26 14:14
---

The iPod Classic has a Genius button. You hold down the center on a song and it builds a playlist of songs that go with it. Normally iTunes fills the iPod with this data from Apple's service, and it only knows the mainstream stuff, so out of my `1,712` songs only `83` had any Genius data at all. I wanted the button to work for every song, using my own music and no Apple service, so I decided to find out how the iPod stores it. This is part of [gopod](/blog/posts/gopod), my iPod library manager, and I did the investigation together with Claude Code on my real iPod.

## Where the data lives

The iPod keeps Genius data in a SQLite file with three tables: a config table with a `151,212` byte blob in it, a metadata table with four numbers per song, and a similarities table with a ranked list of neighbour songs per song. A song is linked to its Genius entry by one ID inside its own track entry in the database. That's the whole schema, and what's in the blobs is not documented anywhere I could find.

## Press the button and see

So I did it the dumb way. Write something, plug the iPod in, press Genius on the song, and write down what it says. I started with invented rows (my own IDs and made-up numbers) and it said "Genius is unavailable for the selected song", every time. Then I copied Apple's whole row onto one of my own songs, and that one worked, and played a playlist. When I mixed Apple's metadata with my own list, or my metadata with Apple's list, both failed, so both halves have to be valid.

The first recipe that worked was to copy a few real Apple metadata rows exactly (duplicates are fine, invented numbers are not) and write my own neighbour lists, each with the song's own ID placed near the end. I gave `1,626` songs Genius data this way and the button started working for them. It played songs that my similarity model had picked, which was a nice moment.

## The blob nobody wants to explain

Then I wiped the iPod to see what a clean one needs, and it said "Connect to iTunes to activate Genius". It turned out the config blob is what activates it, and the library ID can be literally anything, a random one worked exactly like Apple's. But I had to copy Apple's blob, which I didn't want to depend on, so I decoded it.

The blob is a table of iTunes Store genre IDs (Rock, Hip-Hop, Classical and so on) that says which genres are allowed to mix, and the metadata's first number is the song's genre. Then came the confusing part. I cut the blob down in different ways and everything failed, until one cut that worked, and the only difference was that I had accidentally zeroed the last `128` bytes. With that trailer zeroed, even a blob with a single record worked. Later I took the firmware apart in Ghidra and found out why: the blob isn't a genre table, it's a list of constraints, and the trailer is five more constraints that make the firmware strict (one of the numbers in it is `604800`, which is exactly a week in seconds). A zeroed trailer ends the list early, so only the genre check is left.

After that gopod could make all of it itself, the SQLite file, the blob, the ID, without anything from Apple.

## Similarity from sound

For the neighbour lists I first used sound measurements I had written by hand (brightness, tempo, timbre), and they put songs from completely different scenes together. What fixed it was a neural model that scores a song against `400` music styles (Discogs-EffNet). Two songs are as similar as the cosine of their style scores. It analyzes my `1,711` songs in about `12` minutes. I tried a GPU and it didn't help at all, since loading a file takes `3.4` times longer than scoring it.

I also let my Last.fm history nudge the picks, but only among songs that already sound alike, so listening a lot can never push a song into a scene it doesn't belong to. A weight of `0.10` turned out to be too much (one song with `43` plays went from `45` lists to `228`), so the default is `0.03`.

## Families and mixes

With one genre for every song the firmware applies no genre filter, so I made my own. gopod groups the library into `12` families with k-means on the style scores, names each one after its two strongest styles, and gives them their own genre IDs. Mine came out as things like alternative rock, hardcore, cloud rap, J-pop, heavy metal, speedcore, breakcore and techno. The firmware accepted it, the playlists stay inside a family, and by ear it sounded "a bit better".

Then the Genius Mixes. The firmware says iTunes creates them, but a mix is an ordinary playlist with one byte set in its header. With that byte set, the iPod lists it under Music > Genius Mixes, starts from its first song, and just keeps going with Genius picks forever. Each one has its own cover, so gopod makes a `2x2` collage of four of its songs' covers. I made `12` mixes, one per family, and all of them show their collage and play.

## Things I never figured out

- Every single Linkin Park song is "unavailable" with Apple's own data, all `5` I tried, even though their lists look completely fine.
- One song of mine was refused when I installed a full list, but worked with an older list, and every partial mix of the two worked too. My best guess, after reading the firmware, is that one of those constraints limits how many neighbours can share a value, but that's only a hypothesis from a single failure, and one of my own counterexamples doesn't fit it, so I never settled it.

## iTunes erases everything

If you plug the iPod into iTunes with automatic sync after gopod installed its Genius data, iTunes rewrites the database and clears every Genius ID I wrote. It also deleted the two songs I had added, files included, since they weren't in iTunes' library. So gopod's Genius data gets reinstalled afterwards, and I don't plug the iPod into iTunes between installs.

## Conclusion

On a fully wiped iPod with `3,197` songs analyzed and installed, I pressed Genius on a Linkin Park song and got a playlist of Linkin Park and similar-sounding artists, and it was good. I checked prior art only after I had decoded the blobs: libgpod defines the tables, and the track link is documented in dstaley's clickwheel docs (I had found the same offset already), but nothing I found documents what goes in the blobs.

The biggest lesson was to change exactly one thing per trial and keep the theories that turned out wrong in the notes. Several of my early conclusions turned out to be wrong, and I only noticed because they were written down.
---
title: Signing an iPod nano's library by emulating its own firmware
description: How I worked out the signature the iPod nano 5G wants on its library, and wrote a generator that doesn't need iTunes
author: skver
tags: ["#ipod", "#reverse-engineering", "#emulation"]
date: 2026-10-05 10:30
---

My iPod Classic only needed a checksum I could work out from the device's GUID ([that story is here](/blog/posts/gopod)), but then I got a spare iPod nano 5G, the camera one, and it turned out to be a completely different beast. This is the story of how I ended up running Apple's own signature code inside an emulator. I worked on this together with Claude Code, but a good part of it, like figuring out the encryption and a lot of the reverse engineering, was me. I did it on a spare nano with a worn battery, after taking a byte-for-byte backup of the whole volume before the first write.

## The nano doesn't read the database I expected

The nano 5G has an `iTunesCDB` like the older iPods, so I started there. I changed one letter of a song title in it, with both signatures recomputed and valid, and nothing changed on the screen. It turns out the nano doesn't show that file at all, it shows a folder of SQLite databases (`iTunes Library.itlp`). I changed the same title in `Library.itdb` and it showed up immediately, and that file has no signature at all.

The one that matters is `Locations.itdb`, which holds where every song's file is. It has a signature file next to it (`Locations.itdb.cbk`), and the nano checks it. I swapped two song paths and left the old signature, and the library was completely empty. Rebuilt and signed properly, the library came back and the swap took effect. So any change that touches `Locations.itdb`, which is every song you add or remove, needs a valid signature, and a stale one isn't ignored.

## A signature with a secret

The signature is `46` bytes: a version, `12` random bytes, and `32` bytes of AES ciphertext. The AES key is a constant that has been public in libgpod for twenty years. The interesting part is the IV, which is different for every device and every signature. Because of how CBC works, you can recover the IV from any signature the device already accepted, so a pair of (IV, random bytes) captured from one signed file can sign anything else on that same device. That's what libgpod and every other tool I know does, and it's what gopod does too.

But it still bothered me that you can only get that pair from a signature you already have. The two signatures iTunes had written on my nano had completely different IVs and random bytes, and nothing simple related them. I also found out that mixing the random bytes of one with the IV of another gets rejected, so the nano really ties the two together. So where does the IV come from?

It isn't fused into the chip either, since other tools already existed that can make a working pair from nothing but a device's public GUID. And the secret survives a wipe: I repartitioned the nano, reinstalled the firmware and reformatted it, then restored my library from the backup, signed it with the pair I had saved before the wipe, and added a song, and it played. An empty library proves nothing here, since a rejected signature also shows an empty library, so the added song is what proved it. The secret belongs to the device, not to its files.

## Running Apple's code in an emulator

So the IV is derived from the device's GUID plus those random bytes, by code in the firmware. The firmware has a function that does the signing, and it works on a decrypted image of the firmware (the public tool for getting one off your own device is [wInd3x](https://github.com/freemyipod/wInd3x)). It's a white-box AES, where the key is mixed into lookup tables, followed by a little recurrence over a big finite field.

After a huge Ghidra session I still didn't want to read all those tables by hand, so I ran the real function in an emulator, Unicorn, and let it tell me. I built that part with a local model instead of Claude, Qwen 3.8 Flash Next (uncensored, `IQ3_S` quant) running on Strata on my V100 ([that story is here](/blog/posts/strata-v100)). The script runs the signature routine from the firmware image, reads the key and constants out of the running code, works out where the tables are from which memory it actually reads, and solves the byte permutations by searching for what stays constant. Then it checks itself against samples it never fitted on, and refuses to write anything if the check isn't exact. Nothing is hardcoded.

The result is a small Go tool, [hash72](https://github.com/sskver/hash72), which prints a valid pair from only the GUID.

## Does it actually work?

I checked it a few ways:

- It reproduces four signature pairs made by code that never saw my implementation (two from Apple's own iTunes on a real nano, and two from other generators), byte for byte.
- Apple's own verifier code, run offline in the emulator, accepts my signatures and rejects ones built with arbitrary IVs. One funny detail: the firmware runs the white-box three times per signature and accepts the IV from any of them, comparing after each round and stopping at the first match.
- And the real test. I deleted the signature file from the nano, which made the library show as empty, wrote one made by my tool, and the nano showed its whole library again. The file it left was byte-identical.

## What I didn't put in gopod

I want to be clear about where I drew a line. This is about interoperability: the signature is an integrity check over a database file, it isn't access control over content (everything on the device is already readable), and the AES key is the public libgpod one. The point is that you can update the library on a device you own without iTunes.

But gopod is a tool people install to look after their own music, and I decided that a general-purpose generator for these signatures doesn't belong inside it. So gopod only captures a pair from a signature the device has already accepted and reuses it, like every other tool does, and it doesn't link to, call or ship hash72. That's a decision about what belongs in an everyday app, not about whether the generator works. The generator is a separate repo, and it doesn't include any firmware, it doesn't ship any bytes copied from Apple's binary (everything is rebuilt from an image you supply yourself), and it only supports the last nano 5G firmware build, failing loudly on anything else instead of producing wrong output.

## Conclusion

The nano now works in gopod, it manages all of it: adding and removing songs, ratings, playlists, covers and restoring its firmware, all tried on the real device. My favorite part was that I didn't have to read those tables by hand, I let the real code run in the emulator and watched what it touched. If a function is a black box, an emulator will happily show you everything it does.
---
title: Making an LLM engine faster on a GPU it doesn't support
description: Profiling and patching a mixture-of-experts inference engine for my old Tesla V100, and the pull requests that came out of it
author: skver
tags: ["#ml", "#cuda", "#llm"]
date: 2026-10-20 13:12
---

<script context="module">
  import Image from "#lib/components/image.svelte";
</script>

I have a Tesla V100 `32GB` in my home server and I wanted to run a big model on it. [Strata](https://github.com/Niko1221/Strata) is an engine that runs a `~125B` parameter mixture-of-experts model (`24,576` experts, `10` of them used per token) on a single consumer GPU, it keeps the hottest experts in VRAM, all of them in RAM, computes the misses on the CPU and does speculative decoding on top. It supports RTX 20 series and newer though, and the V100 is Volta, so officially "not planned for now". There's an experimental sm_70 build, so I tried that, and it worked, it was just slower than it should be. So I've decided to find out why.

## Where the time goes

The thing you wait for when you paste a big file into an agent is prompt processing (prefill), so I looked at that. A `20K` token prompt took around `22` seconds. I ran Nsight Systems over it and the biggest buckets were attention (`20%`), the expert gate/up GEMMs (`18%`) and something called the hyper-connection read (`15.8%`), which turned out to be mostly one single kernel.

## Fix 1: bf16 on a GPU without bf16

Volta has no bf16 tensor cores, so cuBLAS was running the engine's bf16 projections with a generic CUDA-core kernel, which was about `10%` of the whole GPU time. The fix is kinda silly: convert both operands to fp16 in a scratch buffer, clamp them, and use the fp16 tensor core path that already exists. The hyper-connection stage went from `3,428 ms` to `1,242 ms` at `20K` tokens.

## Fix 2: the attention kernel

On Volta the prompt attention falls back to an older kernel, and it was bound by shared memory traffic. I cut the shuffles from `60` to `16` per cell, and made it score two cells per step so each lane only loads its piece of q from shared memory once for both of them, that was the big one. Four cells per step was slower since the extra registers cost occupancy. The attention stage went from `4,302 ms` to `2,667 ms`, and the output is byte-for-byte identical to before.

Together a `20K` token prompt went from `896` to `1,100` tokens per second. Decode didn't change at all, since all of this only touches prefill.

<Image src="/blog/posts/strata-v100/prefill-speed.svg" alt="Bar chart of prompt processing speed in tokens per second. 8K prompt: 874 upstream, 934 with the attention fix, 1066 with both fixes (+22%). 20K prompt: 896, 960 and 1100 (+23%)." />

## Is it still correct?

The attention change is bit-exact, but the bf16 one can't be, fp16 rounds differently. To see how much it matters I took `24` slices of source code, prefilled each of them with upstream and with my version, and compared the next token distribution right after the prompt. The mean KL was `8.4e-3` (max `3.7e-2`), the top token was the same in `23` of `24` (the odd one was a near tie), and the perplexity of the real next token was `3.448` against `3.420`.

Oh and one funny thing I found out, this model amplifies any harmless reordering of the math by a lot. Just changing the chunk size from `8192` to `4096` moves the logits by about `6.5%` relative RMS, so KL on its own isn't really a good measure of damage, I look at the true token's log-probability instead.

## The pull request

I opened a pull request upstream ([#540](https://github.com/Niko1221/Strata/pull/540)). The maintainer had said Volta isn't planned but that "if someone brings a V100 build that passes our exactness tests, we'll look at it again", so that was the goal. Their parity tests had identical results with and without my changes, `29` pass and the same `6` fail (all of those need missing data, AVX2 on my CPU, or the tensor core attention that doesn't run on sm_70).

I did all of this with Claude Code, it ran the profiling, wrote the changes and did the measurements on my V100, and I went through what it did. I also had a second Claude model review the commits cold, without seeing any of the work, and that actually found real problems:

- The remainder GEMMs of the BF16X2 mode have values so small that they land in fp16's subnormal range, so those stay on cuBLAS now.
- I was clamping infinity to `65504`, which is wrong, only finite overflow should be clamped.
- My attention change had grown the kernel's shared memory from `15.5 KB` to `18.5 KB`, which could cost occupancy on other GPUs, so I aliased the new buffer onto one that's already dead by then.
- A cache that should have been atomic.

I put the disclosure in the PR text too. Then two more pull requests showed up from someone else, one of them did exactly the same bf16 trick as mine (heh), and the other one is a proper tensor core attention kernel for Volta. That one stacks on top of mine for another `+8.5%` to `+9%` at `8K` and `20K` tokens.

## The big free win

Later I moved to a community fork of the V100 build and profiled again. The expert GEMMs are `45%` of a `20K` prefill now, and they only reach about `27%` of the dp4a peak, since Volta has no int8 tensor cores. I wired a tensor core kernel into the down projection for a `+3.7%`, and then wrote tensor core kernels for the rest of the expert layers too.

But the biggest win of that whole round was a command line flag. The prefill chunk size defaulted to `8192` tokens, and with bigger chunks every expert gets more rows per GEMM and, more importantly, the experts that don't fit in VRAM get streamed over PCIe fewer times. At `50K` tokens it went from `1,427` to `1,655` tokens per second, and the time to first token at `140K` went from `103.6 s` to `92.0 s`. It costs nothing.

<Image src="/blog/posts/strata-v100/chunk-size.svg" alt="Line chart of prompt processing speed against prompt length for prefill chunk sizes 8192, 16384 and 32768. At 2K tokens they are equal at about 900. At 50K tokens the speeds are 1427, 1552 and 1655, and at 140K 1375 for 8192 and 1563 for 32768." />

## Things that didn't work

A lot, honestly. Batching the shared memory loads, nothing. Splitting the down projection over more blocks was slower (decode `67.7` down to `64.2`). Running the expert GEMMs in fp16 instead of the int8 kernels was slower too (`948` against `1,116` tokens per second). Deeper speculation was a wash, a 4-bit KV cache was slower and lost precision, software pipelining the tensor core kernel did exactly nothing (`9.97 ms` against `9.99`), and a second GPU wouldn't help since the CPU expert path isn't what limits decode.

## Nsight Compute ate all my RAM

Nsight Compute needs root and it snapshots GPU memory into host RAM, my engine went from `55 GB` to `67 GB` resident and the machine froze, twice, with a hard reset each time. I put earlyoom on the box and capped the ZFS cache at `16 GiB` so it would at least kill the right process instead of freezing. Oh and during all this one of my RAM sticks started throwing ECC errors, which didn't help either. In the end the real fix was boring, I bought more RAM, and after that it worked fine.

## The biggest win wasn't a kernel

For using it as a local agent the model overthinks a lot, `96%` of its output was thinking. Asking for low effort cut a simple coding question from about `2,300` thinking tokens to `470-674`, which beats any kernel I wrote.

## Conclusion

In the end prompt reading on the server went from `868` / `969` / `928` to `1,044` / `1,223` / `1,161` tokens per second for `10K` / `20K` / `22K` token prompts, which is `+20` to `+26%`, and decode stayed around `68-70` tokens per second. Profile before you optimize, check exactness and not only speed, and sometimes the best optimization is a flag you didn't know about.
