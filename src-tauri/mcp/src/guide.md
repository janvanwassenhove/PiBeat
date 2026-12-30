# Writing code PiBeat will play

PiBeat plays a **subset** of Sonic Pi. Code that works in Sonic Pi may be
rejected here, so call `validate_code` before `run_code` — it parses with the
same parser the app uses and names anything unsupported.

## Supported

- `play :c4` / `play 60`, `play chord(:e3, :minor7)`, `play_pattern_timed`
- `sample :bd_haus, amp: 0.8, rate: 1.1` and the sample params below
- `sleep`, `use_bpm`, `use_bpm_mul`, `with_bpm_mul`
- `use_synth`, `with_synth`, `use_synth_defaults`
- `live_loop :name do ... end`, with `sync: :cue_name`
- `in_thread`, `N.times do |i|`, `while`, `if/elsif/else`
- `with_fx :reverb, room: 0.7 do ... end`, nested
- `define :name do ... end`, `def name(args)`, `.each do |x|`
- `set` / `get`, `cue` / `sync`
- `at`, `time_warp`, `with_swing shift, pulse:, tick:, offset:`
- `ring`, `spread`, `.tick`, `.look`, `choose`, `rrand`, `dice`, `one_in`
- `use_random_seed` for reproducible randomness
- 50+ scales, 20+ chord types

Envelope params on `play`: `amp:`, `pan:`, `attack:`, `decay:`,
`sustain:` (hold time, in beats), `sustain_level:`, `release:`,
`attack_level:`, `decay_level:`, `env_curve:`.

Sample params: `amp:`, `rate:` (negative reverses), `pan:`, `pitch:`,
`rpitch:`, `sustain:`, `beat_stretch:`, `start:`, `finish:`, `lpf:`, `hpf:`,
plus `attack:`/`decay:`/`sustain_level:`/`release:`.

## Not supported — do not use

- `control` — a running synth cannot be changed. Play separate notes instead.
- MIDI (`midi`, `midi_note_on`, …) — parsed, but nothing is sent.
- Lambdas and procs (`f = lambda { ... }`, `f.call`).
- `Time.now` and other Ruby runtime features.

## Things that bite

- **Note length does not follow `sleep`.** A note lasts
  `attack + decay + sustain + release`, defaulting to 1 second
  (`release: 1`). `play :c4` then `sleep 4` gives one second of sound and
  three of silence. Set `sustain:` or `release:` to make it longer.
- **`live_loop` without `stop` is unrolled 500 times** when the piece is
  expanded, and the whole run is capped at 100k events. A dense piece with
  several loops can hit that; add `stop` to a loop for a short run.
- **`sync` is resolved before playback**, over the expanded timeline, not
  live. A cue whose time depends on a random value can match the wrong
  iteration. An unmatched `sync` continues instead of waiting forever.
- **Sample and synth names must exist.** Call `search_assets` and use what it
  returns; an unknown name plays nothing.

## Working order

1. `get_status` — is PiBeat up, is something already playing?
2. `search_assets` — find the sounds you need.
3. `set_buffer` — write the code where the user can see it.
4. `validate_code` — check it parses before making sound.
5. `run_code` — play it. `stop_playback` ends it.
6. `get_logs` — what the engine said.

Write into a buffer rather than only playing a string: the user is looking at
the editor, and code they cannot see is code they cannot keep.
