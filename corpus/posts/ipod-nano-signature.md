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
