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
