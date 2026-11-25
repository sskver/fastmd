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
