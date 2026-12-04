// The hold-to-talk button with a radial spectrum around it, drawn on a canvas.
// Listening: bars follow the microphone level. Thinking: a slow sweep. Speaking: a voice-like
// shimmer (playback has no level feed). Idle: a quiet breath. Reduced motion: a still ring.
import { useEffect, useRef, type MutableRefObject } from "react";
import { MicIcon, SquareIcon } from "lucide-react";
import type { State } from "@/api";
import { cn } from "@/lib/utils";

const BARS = 64;
const SIZE = 220; // CSS px of the canvas
const BUTTON = 104; // CSS px of the button
const INNER = BUTTON / 2 + 8; // where bars start
const MAX_LEN = SIZE / 2 - INNER - 6;

/** Microphone RMS (about 0.001–0.3) to 0–1 on a log scale. */
export function levelToAmp(rms: number): number {
  if (rms <= 0) return 0;
  const db = 20 * Math.log10(rms);
  return Math.min(1, Math.max(0, (db + 55) / 45));
}

export function SpectrumButton({
  state,
  level,
  label,
  disabled,
  onPress,
  onRelease,
}: {
  state: State;
  /** Latest microphone amplitude, 0–1; written by the event handler, read every frame. */
  level: MutableRefObject<number>;
  label: string;
  disabled: boolean;
  onPress: () => void;
  onRelease: () => void;
}) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const stateRef = useRef(state);
  stateRef.current = state;

  useEffect(() => {
    const el = canvas.current!;
    const ctx = el.getContext("2d")!;
    const dpr = window.devicePixelRatio || 1;
    el.width = SIZE * dpr;
    el.height = SIZE * dpr;
    ctx.scale(dpr, dpr);

    const still = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    const bars = new Float32Array(BARS); // smoothed lengths, 0–1
    const seed = Array.from({ length: BARS }, (_, i) => Math.sin(i * 12.9898) * 43758.5453 % 1);
    let smoothLevel = 0;
    let raf = 0;

    const draw = (now: number) => {
      const t = now / 1000;
      const s = stateRef.current;
      smoothLevel += (level.current - smoothLevel) * 0.25;

      for (let i = 0; i < BARS; i++) {
        const a = (i / BARS) * Math.PI * 2;
        let target: number;
        if (still) target = 0.12;
        else if (s === "listening") {
          const wobble = 0.55 + 0.45 * Math.sin(t * 9 + i * 0.7 + seed[i] * 6);
          target = 0.06 + smoothLevel * (0.35 + 0.65 * wobble * (0.6 + 0.4 * Math.abs(seed[i])));
        } else if (s === "speaking") {
          const v = Math.sin(t * 7 + i * 0.45) * Math.sin(t * 3.1 + i * 0.9 + seed[i] * 4);
          target = 0.12 + 0.5 * Math.abs(v);
        } else if (s === "thinking") {
          const sweep = (((a - t * 2.6) % (Math.PI * 2)) + Math.PI * 2) % (Math.PI * 2);
          target = 0.05 + 0.45 * Math.max(0, 1 - sweep / 1.4);
        } else {
          target = 0.06 + 0.05 * (0.5 + 0.5 * Math.sin(t * 1.4 + i * 0.35));
        }
        bars[i] += (target - bars[i]) * (target > bars[i] ? 0.45 : 0.12);
      }

      ctx.clearRect(0, 0, SIZE, SIZE);
      const c = SIZE / 2;
      ctx.lineCap = "round";
      ctx.lineWidth = 3;
      ctx.shadowBlur = s === "idle" ? 4 : 12;
      for (let i = 0; i < BARS; i++) {
        const a = (i / BARS) * Math.PI * 2 - Math.PI / 2;
        const len = 3 + bars[i] * MAX_LEN;
        const cos = Math.cos(a);
        const sin = Math.sin(a);
        // Red at the top, orange at the bottom: the ember gradient wrapped around the ring.
        const mix = (1 - Math.cos(a + Math.PI / 2)) / 2;
        const r = 223 + (255 - 223) * mix;
        const g = 4 + (107 - 4) * mix;
        const b = 10 + (39 - 10) * mix;
        const alpha = s === "idle" ? 0.45 : 0.95;
        ctx.strokeStyle = `rgba(${r | 0}, ${g | 0}, ${b | 0}, ${alpha})`;
        ctx.shadowColor = `rgba(${r | 0}, ${g | 0}, ${b | 0}, 0.8)`;
        ctx.beginPath();
        ctx.moveTo(c + cos * INNER, c + sin * INNER);
        ctx.lineTo(c + cos * (INNER + len), c + sin * (INNER + len));
        ctx.stroke();
      }
      if (!still) raf = requestAnimationFrame(draw);
    };
    raf = requestAnimationFrame(draw);
    return () => cancelAnimationFrame(raf);
  }, [level]);

  return (
    <div className="relative grid place-items-center" style={{ width: SIZE, height: SIZE }}>
      <canvas ref={canvas} aria-hidden className="pointer-events-none absolute inset-0 size-full" />
      <button
        type="button"
        aria-label={label}
        disabled={disabled}
        onPointerDown={onPress}
        onPointerUp={onRelease}
        onPointerLeave={onRelease}
        className={cn(
          "relative grid touch-none place-items-center rounded-full text-white transition-[transform,box-shadow,filter] duration-200 outline-none select-none",
          "bg-ember shadow-[0_10px_40px_-8px_rgb(223_4_10/70%),inset_0_1px_0_rgb(255_255_255/25%)]",
          "hover:brightness-110 focus-visible:ring-4 focus-visible:ring-ring/50 active:scale-95 disabled:opacity-60",
          state === "listening" && "scale-105 shadow-[0_0_60px_-4px_rgb(255_107_39/80%),inset_0_1px_0_rgb(255_255_255/25%)]",
          state === "speaking" && "bg-none bg-white text-[var(--ink)] shadow-[0_10px_40px_-8px_rgb(255_255_255/35%)]",
        )}
        style={{ width: BUTTON, height: BUTTON }}
      >
        {state === "speaking" ? <SquareIcon className="size-7 fill-current" /> : <MicIcon className="size-9" strokeWidth={1.75} />}
      </button>
    </div>
  );
}
