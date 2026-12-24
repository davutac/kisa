const STORAGE_KEY = "kisa-key-sound";
const SAMPLE_RATE = 44_100;
// Even four coincident peaks leave some headroom.
const VOLUME = 0.22;
const MAX_DELAY_MS = 80;

// The quieter case resonances sit below the short, bright knock of the keycap.
const RESONANCES = [
  { hertz: 145, q: 3.5, gain: 0.19 },
  { hertz: 830, q: 1.9, gain: 0.27 },
  { hertz: 1100, q: 3, gain: 0.42 },
  { hertz: 2160, q: 3.2, gain: 1.05 },
  { hertz: 2950, q: 2.7, gain: 0.76 },
  { hertz: 6300, q: 2, gain: 0.16 },
];

const resonate = (samples: Float32Array, sampleRate: number, hertz: number, q: number) => {
  // Two passes of the Audio EQ Cookbook band-pass filter keep the hiss out.
  const angle = (2 * Math.PI * hertz) / sampleRate;
  const alpha = Math.sin(angle) / (2 * q);
  const input = alpha / (1 + alpha);
  const feedback = (2 * Math.cos(angle)) / (1 + alpha);
  const decay = (1 - alpha) / (1 + alpha);

  for (let pass = 0; pass < 2; pass += 1) {
    let x1 = 0;
    let x2 = 0;
    let y1 = 0;
    let y2 = 0;

    for (let i = 0; i < samples.length; i += 1) {
      const x = samples[i];
      const y = input * (x - x2) + feedback * y1 - decay * y2;
      x2 = x1;
      x1 = x;
      y2 = y1;
      y1 = y;
      samples[i] = y;
    }
  }
};

/** A short burst of noise excites the key and case, sometimes with a second contact. */
export const renderKey = (sampleRate: number, random = Math.random) => {
  const length = Math.round(sampleRate * 0.065);
  const noise = new Float32Array(length);
  const contact = random() < 0.25 ? 0.018 + random() * 0.011 : Infinity;

  for (let i = 0; i < length; i += 1) {
    const time = i / sampleRate;
    const knock = Math.exp(-Math.max(0, time - 0.00185) / 0.00085);
    const rattle = 0.056 * Math.exp(-time / 0.017);
    const bounce = time < contact ? 0 : 0.22 * Math.exp(-(time - contact) / 0.001);
    noise[i] = (random() * 2 - 1) * (knock + rattle + bounce);
  }

  const sound = new Float32Array(length);
  const band = new Float32Array(length);
  for (const { hertz, q, gain } of RESONANCES) {
    band.set(noise);
    resonate(band, sampleRate, hertz, q);
    for (let i = 0; i < length; i += 1) {
      sound[i] += band[i] * gain;
    }
  }

  const peak = sound.reduce((max, value) => Math.max(max, Math.abs(value)), 0);
  return sound.map((value, i) => {
    const fade = Math.max(0, Math.min(1, (0.051 - i / sampleRate) / 0.011));
    return (value / (peak || 1)) * fade;
  });
};

let enabled = true;
try {
  enabled = localStorage.getItem(STORAGE_KEY) !== "off";
} catch {
  // Storage may be disabled. The switch still works for this visit.
}

export const isKeySoundOn = () => enabled;

// Keyboard codes and pointer IDs are distinct even when they press the same key.
type Input = string | number;
const releases = new Map<Input, () => void>();
let context: AudioContext | undefined;
let pending: { input?: Input; time: number } | undefined;

export const silenceKeys = () => {
  pending = undefined;
  releases.clear();
};

export const setKeySound = (on: boolean) => {
  silenceKeys();
  enabled = on;
  try {
    localStorage.setItem(STORAGE_KEY, on ? "on" : "off");
  } catch {
    // Keep the choice in memory.
  }
};

const play = (audio: AudioContext, pitch: number, volume: number) => {
  if (!enabled || audio.state !== "running") {
    return false;
  }

  try {
    const samples = renderKey(SAMPLE_RATE);
    const buffer = audio.createBuffer(1, samples.length, SAMPLE_RATE);
    buffer.copyToChannel(samples, 0);

    const source = audio.createBufferSource();
    const gain = audio.createGain();
    source.buffer = buffer;
    source.playbackRate.value = pitch;
    gain.gain.value = volume;
    source.connect(gain).connect(audio.destination);
    source.start();
    return true;
  } catch {
    return false;
  }
};

export const pressKey = async (label: string, input?: Input) => {
  if (!enabled) {
    return;
  }

  try {
    context ??= new AudioContext({ latencyHint: "interactive" });
    const audio = context;

    // A modifier alone may leave resume() pending until a later gesture.
    // Only the most recent press can start, and only while it is still fresh.
    pending = undefined;
    if (audio.state !== "running") {
      const request = { input, time: performance.now() };
      pending = request;
      await audio.resume();
      if (pending !== request || performance.now() - request.time > MAX_DELAY_MS) {
        return;
      }
      pending = undefined;
    }

    const base = "⌘⇧↵".includes(label) ? 0.9 : 0.97;
    const pitch = base + ((label.charCodeAt(0) * 7) % 17) * 0.004 + Math.random() * 0.012;
    const volume = VOLUME * (0.9 + Math.random() * 0.1);
    if (play(audio, pitch, volume) && input !== undefined) {
      releases.set(input, () => play(audio, pitch * 1.08, volume * 0.35));
    }
  } catch {
    // Audio may be unavailable or the browser may refuse to resume it.
  }
};

export const releaseKey = (input: Input, audible: boolean) => {
  if (pending?.input === input) {
    pending = undefined;
  }
  if (audible) {
    releases.get(input)?.();
  }
  releases.delete(input);
};
