"use client";

/**
 * @author: @dorianbaffier
 * @description: Liquid Glass Button
 * @version: 1.0.0
 * @date: 2026-12-23
 * @license: MIT
 * @website: https://kokonutui.com
 * @github: https://github.com/kokonut-labs/kokonutui
 */

import { Check, Layers, type LucideIcon } from "lucide-react";
import { Button } from "@/components/ui/Button";
import {
  motion,
  useReducedMotion,
  useSpring,
  useTransform,
} from "motion/react";
import {
  type ComponentProps,
  type CSSProperties,
  Fragment,
  type KeyboardEvent,
  type PointerEvent,
  type RefObject,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { cn } from "@/lib/utils";

/* -------------------------------------------------------------------------
 * The glass
 *
 * Real glass bends what is behind it, mostly near its edge where the surface
 * curves. A bend map holds how far each pixel moves, worked out from the shape
 * of the edge, and an SVG filter applies it to the backdrop. Only Chromium
 * runs an SVG filter as a backdrop. Safari and Firefox get frosted glass with
 * the same rim, tint and shadow.
 * ---------------------------------------------------------------------- */

const clamp = (value: number, min: number, max: number) =>
  Math.min(max, Math.max(min, value));

const CHROMIUM_RE = /Chrom(?:e|ium)\//;
const UNSAFE_ID_RE = /[^\w-]/g;
const REFRACTIVE_INDEX = 1.5;

const subscribeNever = () => () => undefined;
const canRefract = () =>
  typeof navigator !== "undefined" && CHROMIUM_RE.test(navigator.userAgent) &&
  typeof ResizeObserver !== "undefined" && typeof CSS !== "undefined" &&
  CSS.supports?.("backdrop-filter", "url(#glass)") === true;

const MotionButton = motion.create(Button);
const observeMotionSetting = (notify: () => void) => {
  if (typeof MutationObserver === "undefined") return () => {};
  const observer = new MutationObserver(notify);
  observer.observe(document.documentElement, {attributeFilter:["data-reduce-motion"]});
  return () => observer.disconnect();
};
const reduceInApp = () => document.documentElement.hasAttribute("data-reduce-motion");
const cannotRefract = () => false;

/** How far light shifts at `t`, from the rim (0) to the flat middle (1). */
function bend(t: number) {
  const inverse = 1 - t;
  const height = (1 - inverse ** 4) ** 0.25;
  const slope = inverse ** 3 / Math.max(height, 0.05) ** 3;
  const incoming = Math.atan(slope);
  const refracted = Math.asin(Math.sin(incoming) / REFRACTIVE_INDEX);
  return Math.tan(incoming - refracted) * (0.35 + height * 0.65);
}

/**
 * The bend map is cut in nine, like a stretchable border: four corners, four
 * edges and a still middle. Growing the glass only moves the pieces, so it can
 * change size on every frame without drawing anything again.
 */
const PIECES = ["t", "b", "l", "r", "tl", "tr", "bl", "br"] as const;
type Piece = (typeof PIECES)[number];
// Pieces overlap by this much, so no seam shows between them.
const LAP = 1;

function drawPieces(radius: number, bezel: number) {
  const size = radius * 2 + 8;
  const canvas = document.createElement("canvas");
  canvas.width = size;
  canvas.height = size;
  const context = canvas.getContext("2d");
  if (!context) {
    return null;
  }
  const steps = 64;
  const profile = Array.from({ length: steps + 1 }, (_, i) => bend(i / steps));
  const strongest = Math.max(...profile);
  const image = context.createImageData(size, size);
  const straight = size / 2 - radius;
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      const px = x + 0.5 - size / 2;
      const py = y + 0.5 - size / 2;
      const qx = Math.abs(px) - straight;
      const qy = Math.abs(py) - straight;
      const corner = Math.hypot(Math.max(qx, 0), Math.max(qy, 0));
      const inside = radius - corner - Math.min(Math.max(qx, qy), 0);
      let nx = 0;
      let ny = 0;
      if (inside < bezel) {
        const t = clamp(inside / bezel, 0, 1);
        const amount = profile[Math.round(t * steps)] / strongest;
        const inCorner = qx > 0 && qy > 0;
        nx =
          -Math.sign(px) * (inCorner ? qx / corner : Number(qx >= qy)) * amount;
        ny =
          -Math.sign(py) * (inCorner ? qy / corner : Number(qy > qx)) * amount;
      }
      const at = (y * size + x) * 4;
      image.data[at] = Math.round(127.5 + nx * 127.5);
      image.data[at + 1] = Math.round(127.5 + ny * 127.5);
      image.data[at + 2] = Math.round(Math.hypot(nx, ny) * 255);
      image.data[at + 3] = 255;
    }
  }
  context.putImageData(image, 0, 0);

  const cut = (x: number, y: number, w: number, h: number) => {
    const piece = document.createElement("canvas");
    piece.width = w;
    piece.height = h;
    piece.getContext("2d")?.drawImage(canvas, -x, -y);
    return piece.toDataURL();
  };
  const c = radius + LAP;
  const far = size - c;
  const mid = size / 2 - 1;
  return {
    t: cut(mid, 0, 2, c),
    b: cut(mid, far, 2, c),
    l: cut(0, mid, c, 2),
    r: cut(far, mid, c, 2),
    tl: cut(0, 0, c, c),
    tr: cut(far, 0, c, c),
    bl: cut(0, far, c, c),
    br: cut(far, far, c, c),
  } satisfies Record<Piece, string>;
}

const place = (piece: Piece, c: number, w: number, h: number) => {
  const farX = w - c;
  const farY = h - c;
  const boxes: Record<Piece, [number, number, number, number]> = {
    t: [c - LAP, 0, w - c * 2 + LAP * 2, c],
    b: [c - LAP, farY, w - c * 2 + LAP * 2, c],
    l: [0, c - LAP, c, h - c * 2 + LAP * 2],
    r: [farX, c - LAP, c, h - c * 2 + LAP * 2],
    tl: [0, 0, c, c],
    tr: [farX, 0, c, c],
    bl: [0, farY, c, c],
    br: [farX, farY, c, c],
  };
  return boxes[piece];
};

const setBox = (
  element: Element | null | undefined,
  [x, y, w, h]: [number, number, number, number]
) => {
  element?.setAttribute("x", `${x}`);
  element?.setAttribute("y", `${y}`);
  element?.setAttribute("width", `${Math.max(w, 0.01)}`);
  element?.setAttribute("height", `${Math.max(h, 0.01)}`);
};

/** One colour channel, bent on its own, so the edge can split the light. */
const CHANNELS = [
  { name: "red", matrix: "1 0 0 0 0  0 0 0 0 0  0 0 0 0 0  0 0 0 1 0" },
  { name: "green", matrix: "0 0 0 0 0  0 1 0 0 0  0 0 0 0 0  0 0 0 1 0" },
  { name: "blue", matrix: "0 0 0 0 0  0 0 0 0 0  0 0 1 0 0  0 0 0 1 0" },
];

/** An SVG filter that bends whatever it is given like the edge of a pane. */
function useBend(
  target: RefObject<HTMLElement | null>,
  {
    radius,
    bezel,
    depth,
    dispersion = 0.06,
  }: { radius: number; bezel: number; depth: number; dispersion?: number }
) {
  const id = `glass-${useId().replace(UNSAFE_ID_RE, "")}`;
  const supported = useSyncExternalStore(
    subscribeNever,
    canRefract,
    cannotRefract
  );
  const filterRef = useRef<SVGFilterElement>(null);
  const [pieces, setPieces] = useState<Record<Piece, string> | null>(null);

  useEffect(() => {
    if (supported) {
      try {
        setPieces(drawPieces(radius, Math.min(bezel, radius)));
      } catch {
        // WebViews can restrict canvas readback. Keep the frosted material.
        setPieces(null);
      }
    }
  }, [supported, radius, bezel]);

  useEffect(() => {
    const element = target.current;
    const filter = filterRef.current;
    if (!(pieces && element && filter)) {
      return;
    }
    const fitPieces = () => {
      const { offsetWidth: w, offsetHeight: h } = element;
      setBox(filter, [0, 0, w, h]);
      for (const piece of PIECES) {
        setBox(
          filter.querySelector(`[result="${piece}"]`),
          place(piece, radius + LAP, w, h)
        );
      }
    };
    fitPieces();
    const observer = new ResizeObserver(fitPieces);
    observer.observe(element);
    return () => observer.disconnect();
  }, [target, pieces, radius]);

  const filter = pieces ? (
    <svg
      aria-hidden="true"
      className="pointer-events-none absolute"
      style={{ width: 0, height: 0 }}
      height={0}
      width={0}
    >
      <filter
        colorInterpolationFilters="sRGB"
        filterUnits="userSpaceOnUse"
        id={id}
        ref={filterRef}
      >
        <feFlood floodColor="rgb(128 128 0)" result="still" />
        {PIECES.map((piece) => (
          <feImage
            href={pieces[piece]}
            key={piece}
            preserveAspectRatio="none"
            result={piece}
          />
        ))}
        <feMerge result="map">
          <feMergeNode in="still" />
          {PIECES.map((piece) => (
            <feMergeNode in={piece} key={piece} />
          ))}
        </feMerge>
        {CHANNELS.map(({ name, matrix }, i) => (
          <Fragment key={name}>
            <feDisplacementMap
              in="SourceGraphic"
              in2="map"
              result={`${name}-bent`}
              scale={depth * 2 * (1 + dispersion * i)}
              xChannelSelector="R"
              yChannelSelector="G"
            />
            <feColorMatrix
              in={`${name}-bent`}
              result={name}
              type="matrix"
              values={matrix}
            />
          </Fragment>
        ))}
        <feBlend in="red" in2="green" mode="screen" result="warm" />
        <feBlend in="warm" in2="blue" mode="screen" result="bent" />
        <feGaussianBlur in="bent" result="smooth" stdDeviation={0.6} />
        <feColorMatrix
          in="map"
          result="edge"
          type="matrix"
          values="0 0 0 0 0  0 0 0 0 0  0 0 0 0 0  0 0 6 0 0"
        />
        <feComposite in="smooth" in2="edge" operator="in" result="rim" />
        <feMerge>
          <feMergeNode in="bent" />
          <feMergeNode in="rim" />
        </feMerge>
      </filter>
    </svg>
  ) : null;

  return { filter, url: pieces ? `url(#${id})` : null };
}

/** Keeps only the outer 1px of a layer, so its light reads as a cut edge. */
const RIM: CSSProperties = {
  padding: 1,
  WebkitMaskImage:"linear-gradient(white,white),linear-gradient(white,white)",
  WebkitMaskClip:"content-box,border-box",
  WebkitMaskComposite:"xor",
  mask: "linear-gradient(#000 0 0) content-box exclude, linear-gradient(#000 0 0)",
};

const rimLight = (angle: number) =>
  `linear-gradient(${Math.round(angle * 10) / 10}deg, var(--lit) 0%, transparent 38%, var(--shade) 72%, var(--lit) 100%)`;

const RADIUS = 20;
const BEZEL = 14;
const DEPTH = 19;

/** The pane itself, filling its parent. The lit side turns to the pointer. */
function Pane({ angle, open }: { angle: ReturnType<typeof useSpring>; open: boolean }) {
  const ref = useRef<HTMLSpanElement>(null);
  const { filter, url } = useBend(ref, {
    radius: RADIUS,
    bezel: BEZEL,
    depth: DEPTH,
  });
  const rim = useTransform(() => rimLight(angle.get()));
  // Without the bend, more blur keeps labels readable over a busy page.
  const backdropFilter = url
    ? `blur(3px) ${url} saturate(1.5)`
    : "blur(22px) saturate(1.55)";
  return (
    <>
      {filter}
      <span
        aria-hidden="true"
        className="pointer-events-none absolute inset-0 rounded-[inherit] bg-[#0d1b32]/65 contrast-more:bg-[#0d1b32] [@media(prefers-reduced-transparency:reduce)]:bg-[#0d1b32]"
        ref={ref}
        style={{
          backdropFilter, WebkitBackdropFilter: backdropFilter,
          backgroundImage: open
            ? "linear-gradient(145deg,#2c415fd9,#0b172bf5 75%,#202432eb)"
            : "linear-gradient(150deg,#dceaff27,#8cb6eb0b 54%,#edbe7a23)",
          boxShadow: open
            ? "inset 0 1px 1px #ecf5ff50,0 12px 32px #020716a8"
            : "inset 0 1px 1px #f5fbff38,inset 0 -2px 5px #04122922,0 3px 12px #03081942",
        }}
      />
      <motion.span
        aria-hidden="true"
        className="pointer-events-none absolute inset-0 rounded-[inherit] [--lit:#ffe3a68a] [--shade:#8cbaeb52]"
        style={{ ...RIM, background: rim }}
      />
    </>
  );
}

/* -------------------------------------------------------------------------
 * The button
 *
 * One pane of glass. Press it and it grows into its menu. Pick a row and it
 * shrinks back to say what happened.
 * ---------------------------------------------------------------------- */

const ROW = 44;
const PAD = 6;
const DONE_MS = 1600;

const GROW = { type: "spring", visualDuration: 0.32, bounce: 0.28 } as const;
const SHRINK = { type: "spring", visualDuration: 0.28, bounce: 0.16 } as const;
const GLIDE = { type: "spring", visualDuration: 0.2, bounce: 0.15 } as const;

export interface LiquidGlassAction {
  id: string;
  label: string;
  icon: LucideIcon;
  /** What the button says for a moment after this action, like "Copied". */
  done?: string;
}

export interface LiquidGlassButtonProps
  extends Omit<ComponentProps<"div">, "children" | "onSelect"> {
  /** What the button says when it is closed. */
  label?: string;
  icon?: LucideIcon;
  actions?: LiquidGlassAction[];
  /** Runs when a row is picked, with that row's id. */
  onSelect?: (id: string) => void;
  /** Which way the button grows. */
  side?: "top" | "bottom";
  /** Which edge stays put while it grows. */
  align?: "start" | "center" | "end";
  /** Width of the open menu in px. */
  menuWidth?: number;
}

const ALIGN = {
  start: { left: 0, x: "0%" },
  center: { left: "50%", x: "-50%" },
  end: { left: "100%", x: "-100%" },
};

const useIsomorphicLayoutEffect =
  typeof window === "undefined" ? useEffect : useLayoutEffect;

const reveal = (visible: boolean) => ({
  opacity: visible ? 1 : 0,
  filter: visible ? "blur(0px)" : "blur(5px)",
});

export default function LiquidGlassButton({
  label = "版本",
  icon: Icon = Layers,
  actions = [],
  onSelect,
  side = "bottom",
  align = "center",
  menuWidth = 212,
  className,
  ...props
}: LiquidGlassButtonProps) {
  const [open, setOpen] = useState(false);
  const [done, setDone] = useState<string | null>(null);
  const [active, setActive] = useState(-1);
  const [closedWidth, setClosedWidth] = useState<number | null>(null);
  const sizer = useRef<HTMLSpanElement>(null);
  const pane = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const rows = useRef<(HTMLButtonElement | null)[]>([]);
  const initialRow = useRef<number | null>(null);
  const returnFocus = useRef(false);
  const menuId = useId();
  const appReduce = useSyncExternalStore(observeMotionSetting, reduceInApp, cannotRefract);
  const reduce = useReducedMotion() || appReduce;
  const angle = useSpring(150, { stiffness: 160, damping: 24 });

  useIsomorphicLayoutEffect(() => {
    const element = sizer.current;
    if (!element) {
      return;
    }
    const measure = () => setClosedWidth(element.offsetWidth || null);
    measure();
    if (typeof ResizeObserver === "undefined") {
      window.addEventListener("resize", measure);
      return () => window.removeEventListener("resize", measure);
    }
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [label, actions]);

  useIsomorphicLayoutEffect(() => {
    if (!open) {
      // The button can only take focus once it is back on screen.
      if (returnFocus.current) {
        returnFocus.current = false;
        trigger.current?.focus({ preventScroll: true });
      }
      return;
    }
    // From the keyboard, land on the first row. From a click, on the menu, so
    // Escape and the arrows work without lighting up a row.
    const first = initialRow.current === null ? list.current : rows.current[initialRow.current];
    first?.focus({ preventScroll: true });
    const handleOutside = (event: globalThis.PointerEvent) => {
      if (!pane.current?.contains(event.target as Node)) {
        setOpen(false);
      }
    };
    const leave = (event: FocusEvent) => {
      if (!pane.current?.contains(event.target as Node)) setOpen(false);
    };
    document.addEventListener("pointerdown", handleOutside);
    document.addEventListener("focusin", leave);
    return () => {
      document.removeEventListener("pointerdown", handleOutside);
      document.removeEventListener("focusin", leave);
    };
  }, [open]);

  useEffect(() => {
    if (!done) {
      return;
    }
    const timer = setTimeout(() => setDone(null), DONE_MS);
    return () => clearTimeout(timer);
  }, [done]);

  const show = (index: number | null) => {
    if (!actions.length) return;
    initialRow.current = index;
    setActive(-1);
    setDone(null);
    setOpen(true);
  };

  const close = () => {
    returnFocus.current = true;
    setOpen(false);
  };

  const pick = (action: LiquidGlassAction) => {
    setDone(action.done ?? null);
    close();
    onSelect?.(action.id);
  };

  const handleKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.nativeEvent.isComposing || event.altKey || event.metaKey || event.ctrlKey) return;
    if (!open) {
      if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        show(event.key === "ArrowUp" ? actions.length - 1 : 0);
      }
      return;
    }
    const at = rows.current.indexOf(
      document.activeElement as HTMLButtonElement
    );
    const last = actions.length - 1;
    const moves: Record<string, number> = {
      ArrowDown: at >= last ? 0 : at + 1,
      ArrowUp: at <= 0 ? last : at - 1,
      Home: 0,
      End: last,
    };
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      close();
    } else if (event.key === "Tab") {
      setOpen(false);
    } else if (Object.hasOwn(moves, event.key)) {
      event.preventDefault();
      rows.current[moves[event.key]]?.focus();
    }
  };

  const handlePointerMove = (event: PointerEvent<HTMLDivElement>) => {
    if (event.pointerType !== "mouse" || reduce) {
      return;
    }
    const box = event.currentTarget.getBoundingClientRect();
    const x = event.clientX - box.left - box.width / 2;
    const y = event.clientY - box.top - box.height / 2;
    // The lit end of the gradient sits opposite the way it points.
    const wanted = (Math.atan2(y, x) * 180) / Math.PI - 90;
    const now = angle.get();
    // Turn the short way round.
    angle.set(now + ((((wanted - now) % 360) + 540) % 360) - 180);
  };

  const spring = open ? GROW : SHRINK;
  const closedSize = { width: closedWidth ?? "100%", height: RADIUS * 2 };
  const openSize = {
    width: menuWidth,
    height: actions.length * ROW + PAD * 2,
  };
  // Every answer is laid out from the start, so the button keeps its width.
  const words = [
    ...new Set([label, ...actions.flatMap((action) => action.done ?? [])]),
  ];

  return (
    <div
      {...props}
      className={cn(
        "relative inline-flex h-10 shrink-0 select-none align-middle font-medium text-sm text-slate-100",
        open && "z-50",
        className
      )}
    >
      <span
        aria-hidden="true"
        className="invisible flex items-center gap-2 whitespace-nowrap px-4"
        ref={sizer}
      >
        <Icon style={{color:"var(--gold)"}} className="size-[18px]" />
        <span className="grid">
          {words.map((word) => (
            <span className="col-start-1 row-start-1" key={word}>
              {word}
            </span>
          ))}
        </span>
      </span>

      <motion.div
        animate={open ? openSize : closedSize}
        className="absolute"
        initial={false}
        onKeyDown={handleKeyDown}
        onPointerMove={handlePointerMove}
        ref={pane}
        style={{
          borderRadius: RADIUS,
          ...ALIGN[align],
          [side === "top" ? "bottom" : "top"]: 0,
        }}
        transition={reduce ? { duration: 0 } : spring}
      >
        <Pane angle={angle} open={open} />

        <MotionButton
          animate={reveal(!open)}
          aria-hidden={open}
          disabled={!actions.length}
          tabIndex={open ? -1 : 0}
          style={{
            borderRadius: "inherit", height: 40, padding: "0 16px",
            color: "var(--ink)", pointerEvents: open ? "none" : "auto",
          }}
          aria-controls={menuId}
          aria-expanded={open}
          aria-haspopup="menu"
          className="absolute inset-0 flex cursor-pointer items-center justify-center gap-2 whitespace-nowrap"
          inert={open}
          initial={false}
          onClick={(event) => show(event.detail === 0 ? 0 : null)}
          ref={trigger}
          transition={reduce ? { duration: 0 } : { duration: open ? 0.1 : 0.22, delay: open ? 0 : 0.08 }}
          type="button"
        >
          {done ? (
            <Check aria-hidden="true" style={{color:"var(--gold)"}} className="size-[18px]" />
          ) : (
            <Icon aria-hidden="true" style={{color:"var(--gold)"}} className="size-[18px]" />
          )}
          <span aria-live="polite">{done ?? label}</span>
        </MotionButton>

        <div className="pointer-events-none absolute inset-0 overflow-hidden rounded-[inherit]">
          <motion.div
            animate={reveal(open)}
            aria-label={label}
            aria-hidden={!open}
            className={cn(
              "absolute left-1/2 -translate-x-1/2 outline-hidden",
              open && "pointer-events-auto"
            )}
            id={menuId}
            inert={!open}
            initial={false}
            onPointerLeave={() => setActive(-1)}
            ref={list}
            role="menu"
            style={{
              width: menuWidth - PAD * 2,
              [side === "top" ? "bottom" : "top"]: PAD,
            }}
            tabIndex={-1}
            transition={reduce ? { duration: 0 } : { duration: open ? 0.22 : 0.1, delay: open ? 0.06 : 0 }}
          >
            {/* One highlight glides between the rows. */}
            <motion.span
              animate={{
                y: Math.max(active, 0) * ROW,
                opacity: active < 0 ? 0 : 1,
              }}
              aria-hidden="true"
              className="absolute inset-x-0 top-0 bg-amber-200/10"
              initial={false}
              style={{ height: ROW, borderRadius: RADIUS - PAD }}
              transition={{
                y: reduce ? { duration: 0 } : GLIDE,
                opacity: { duration: reduce ? 0 : 0.12 },
              }}
            />
            {actions.map((action, i) => (
              <Button
                className="relative flex w-full cursor-pointer items-center gap-3 rounded-[14px] px-3.5 text-left"
                key={action.id}
                onClick={() => pick(action)}
                onFocus={() => setActive(i)}
                onPointerMove={() => setActive(i)}
                ref={(element) => {
                  rows.current[i] = element;
                }}
                role="menuitem"
                style={{ height: ROW, color: "var(--ink)", background: "transparent" }}
                tabIndex={-1}
                type="button"
              >
                <action.icon
                  aria-hidden="true"
                  style={{color:"var(--gold)"}} className="size-[18px] shrink-0"
                />
                <span className="truncate">{action.label}</span>
              </Button>
            ))}
          </motion.div>
        </div>
      </motion.div>
    </div>
  );
}
