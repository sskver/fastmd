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
