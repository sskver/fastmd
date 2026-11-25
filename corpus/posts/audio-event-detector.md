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
