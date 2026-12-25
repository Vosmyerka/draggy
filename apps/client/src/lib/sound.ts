let audioCtx: AudioContext | null = null;
let masterVolume = 0.7;

export function setSoundVolume(vol: number) {
  masterVolume = Math.max(0, Math.min(1, vol));
}

function getCtx(): AudioContext | null {
  try {
    if (!audioCtx) {
      audioCtx = new AudioContext();
    }
    if (audioCtx.state === 'suspended') {
      void audioCtx.resume();
    }
    return audioCtx;
  } catch {
    return null;
  }
}

function tone(freq: number, durationSec: number, gainPeak = 0.14, type: OscillatorType = 'sine', delaySec = 0) {
  if (masterVolume <= 0.001) return;
  const ctx = getCtx();
  if (!ctx) return;
  const scaled = Math.max(0.002, gainPeak * masterVolume * 1.4);
  const now = ctx.currentTime + delaySec;
  const osc = ctx.createOscillator();
  const gain = ctx.createGain();
  osc.type = type;
  osc.frequency.setValueAtTime(freq, now);
  gain.gain.setValueAtTime(0.001, now);
  gain.gain.exponentialRampToValueAtTime(scaled, now + 0.01);
  gain.gain.exponentialRampToValueAtTime(0.001, now + durationSec);
  osc.connect(gain);
  gain.connect(ctx.destination);
  osc.start(now);
  osc.stop(now + durationSec + 0.02);
}

export function playLightRed() {
  tone(440, 0.09, 0.15, 'triangle');
}

export function playLightGreen() {
  tone(880, 0.28, 0.18, 'triangle');
}

export function playGateSplit() {
  tone(660, 0.07, 0.11, 'sine');
}

export function playPersonalBest() {
  tone(740, 0.08, 0.13, 'sine', 0);
  tone(988, 0.14, 0.14, 'sine', 0.08);
}

export function playFinish() {
  tone(523.25, 0.09, 0.14, 'triangle', 0);
  tone(659.25, 0.09, 0.14, 'triangle', 0.09);
  tone(783.99, 0.22, 0.16, 'triangle', 0.18);
}

export function playFalseStart() {
  tone(160, 0.25, 0.18, 'sawtooth');
}

/** Light, pleasant chime for Judge HUD announcements & penalties */
export function playNotify() {
  tone(587.33, 0.08, 0.09, 'sine', 0);
  tone(880.0, 0.13, 0.08, 'sine', 0.075);
}

/** Soft attention double-tone for Red Flag / DSQ notifications */
export function playAlertRed() {
  tone(330, 0.11, 0.12, 'triangle', 0);
  tone(261.63, 0.18, 0.12, 'triangle', 0.12);
}
