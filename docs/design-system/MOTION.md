# Cavetto Design System — Motion Specification (P3)

- **Status:** Accepted P3 specification (implements [Design Philosophy — Spatial Continuity](./PHILOSOPHY.md#6-unified-identity-adaptive-presentation) & [Visual Language](./VISUAL_LANGUAGE.md))
- **Technical execution architecture:** [Cavetto Motion Architecture — Runtime & DevTools](../specs/motion.md) & [Core Presentation](../../crates/cavetto-core/src/presentation.rs::Presentation)
- **Host capability & audit baseline:** [Host Capability & Presentation Audit](../evidence/HOST_CAPABILITY_AND_MOTION_AUDIT.md)
- **JS/TS realization:** [`packages/ui-kit/tokens.ts`](../../packages/ui-kit/tokens.ts) (`motion` tokens, re-exported via [`tokens.js`](../../packages/ui-kit/tokens.js)) & Rust engine ([`MotionClock`](../../crates/cavetto-motion/src/clock.rs::MotionClock))

---

## 1. Motion Direction: Apple Fluid Continuity on Architectural Geometry

Cavetto adopts **Apple Human Interface Guidelines / SwiftUI fluid spring dynamics and spatial continuity principles** as its normative motion standard, mapped honestly onto [Zed GPUI](../specs/gpui-backend.md) [`v1.30.2`](../specs/gpui-backend.md) capabilities:

1. **Interruptible & velocity-conserving by default:** Interactive and transition properties are driven by continuous physical springs rather than non-interruptible fixed timers whenever spatial or layout feedback is involved. Retargeting mid-flight preserves current position and instantaneous velocity.
2. **Spatial origin & continuity (`SharedElement` / `Container Transform`):** Moving surfaces retain continuous geometry (`bounds`, `cornerRadius`, `opacity`, `background`, `boxShadow`) from their source anchor to their target destination. Elements do not pop abruptly or vanish without a continuous handoff.
3. **Gesture velocity projection:** Direct manipulation (`interactiveSpring`) tracks pointer/touch displacement 1:1 during drag and projects release velocity into the settling spring (`smooth` / `snappy`) so commit/cancel transitions feel physically continuous.
4. **Honest renderer boundary (Zed `v1.30.2` + `EX-GPUI-UPSTREAM`):** Animation never claims unsupported GPU effects. Subtree 2D transforms (with inverse hit-testing), compositor layers, and content/backdrop blur are provided on the pinned Zed `v1.30.2` backend via the controlled `EX-GPUI-UPSTREAM` compositor patchset ([`gpui-backend.md`](../specs/gpui-backend.md)); where a platform/backend lacks 3D perspective or offscreen capture, Host presentation executes **Bounds/Lookahead FLIP + `deferred()` `LiveProxy`/`ResourceProxy` + declared cross-fade/scrim fallbacks** with explicit capability reporting.
5. **Accessibility (`reduceMotion`):** Spatial displacement, overshoot bounce, and container scaling collapse cleanly to subtle, short opacity cross-fades (`<= 140ms`) or immediate `Finish`, always preserving semantic navigation, focus restoration, and completion state.

---

## 2. Authoritative Spring Physics & `(duration, bounce)` Model

Cavetto standardizes Apple's perceptual spring parameterization `(duration_ms, bounce)` and analytically converts every preset to physical `(stiffness, damping, mass = 1.0)` constants inside `crates/cavetto-motion`:

Let $T = \text{duration\_ms} / 1000.0$ ($T > 0$) and $b = \text{clamp}(\text{bounce}, -0.95, 0.95)$:

$$\omega_n = \frac{2\pi}{T}, \qquad k = m \cdot \omega_n^2$$

$$\zeta = \begin{cases} 1 - b & b \ge 0 \quad (\text{underdamped / critically damped}) \\ \dfrac{1}{1 + b} & b < 0 \quad (\text{overdamped}) \end{cases}, \qquad c = 2 \zeta \sqrt{m k}$$

Exact analytical damped harmonic integration (implemented directly in L1 [`crates/cavetto-motion`](../../crates/cavetto-motion/src/solver.rs::step_analytical_spring), without depending on GPUI/Zed) evaluates $(x(t), v(t))$ with zero Euler drift.

### 2.1 Normative Spring Presets

| Preset Token | `(duration_ms, bounce)` | Derived `(stiffness, damping, mass)` | Behavioral Profile | Primary Usage |
|---|---|---|---|---|
| `motion.spring.smooth` | `(500, 0.00)` | `(157.91, 25.13, 1.0)` | Critically damped, zero overshoot | Sheet/Dialog enter & exit, Container Transform, Layout/FLIP reflow, route transitions |
| `motion.spring.snappy` | `(380, 0.15)` | `(273.39, 28.11, 1.0)` | Crisp micro-overshoot, fast settle | Switch/Checkbox/Toggle state, Tab indicator slide, Menu/Popover reveal, hover/press settle |
| `motion.spring.bouncy` | `(500, 0.30)` | `(157.91, 17.59, 1.0)` | Expressive energetic overshoot | Badge pop, Toast notification emphasis, success confirmations |
| `motion.spring.interactive` | `(150, 0.14)` | `(1754.60, 72.05, 1.0)` | Tight low-lag tracking | Direct drag / edge swipe / BottomSheet tracking before finger release |
| `motion.spring.default` | `(450, 0.05)` | `(194.96, 26.53, 1.0)` | Balanced general fallback | Default `Animated` spring when no preset is specified |

---

## 3. Inertial Scroll, Rubber-Banding & Boundary Physics

Aligned with Apple scroll physics:

| Token | Value | Semantics |
|---|---|---|
| `motion.decay.normal` | `0.998` | Per-millisecond velocity retention for standard ScrollArea / VirtualList fling |
| `motion.decay.fast` | `0.990` | Per-millisecond deceleration for compact pickers / carousels |
| `motion.rubberBand.coefficient` | `0.55` | Asymptotic resistance $f(x, d) = \left(1 - \frac{1}{\frac{x \cdot c}{d} + 1}\right) \cdot d$ beyond scroll bounds |
| `motion.overscroll.snapBack` | `motion.spring.smooth` | Critically damped boundary recovery on release |

Nested scroll handoff follows pre-scroll → scroll consumption → post-scroll propagation and pre-fling → fling → boundary velocity handoff to parent scroll domains.

---

## 4. Duration Scale & Easing Tokens (Non-Spring Paint / Opacity)

Reserve time-based easing for non-physical optical channels (`opacity`, `background` tint, `color`, `borderColor`, `backdrop` scrim) and micro-feedback:

```json
{
  "duration": {
    "instant": 0,
    "micro": 90,
    "compact": 180,
    "standard": 280,
    "emphasized": 420,
    "reducedCrossfadeMax": 140
  },
  "easing": {
    "linear": [0.0, 0.0, 1.0, 1.0],
    "standard": [0.2, 0.0, 0.0, 1.0],
    "easeIn": [0.42, 0.0, 1.0, 1.0],
    "easeOut": [0.0, 0.0, 0.58, 1.0],
    "easeInOut": [0.42, 0.0, 0.58, 1.0]
  }
}
```

### Asymmetric Enter / Exit Defaults

- **Enter (`OverlayScope`, `Toast`, `Popover`, `AnimatedPresence`):** `opacity` (`compact: 180ms`, `easeOut`) + geometry/position (`motion.spring.snappy` or `motion.spring.smooth`).
- **Exit (`OverlayScope` close retention, dismiss):** `opacity` (`150ms`, `easeIn`) + `smooth` settle (`180ms`–`220ms`), keeping non-interactive proxy presentation alive until completion barrier.

---

## 5. Semantic Choreography & Interruption Defaults

| [Scenario](../specs/evidence-replay-and-testing.md) | Recommended Preset | Default Interruption Policy |
|---|---|---|
| Control state (`Switch`, `Toggle`, `Tabs` pill, `Slider` snap) | `motion.spring.snappy` | `Retarget` (preserve position & velocity) |
| Shared Element / Container Transform (`SharedElement`, `Card` -> `Detail`) | `motion.spring.smooth` | `ContinueVelocity` / `Reverse` if cancelled mid-flight |
| Bottom Sheet / Edge Drag release | Track with `motion.spring.interactive` -> settle with `motion.spring.smooth` (injecting release velocity) | `Retarget` on re-grab |
| Layout Reflow / List Reorder (Lookahead FLIP) | `motion.spring.smooth` | `Retarget` |
| Modal Backdrop Scrim | `opacity` (`compact: 180ms`, `easeOut` enter / `150ms`, `easeIn` exit) | `Blend` / `Retarget` |
| Reduced [Motion](../specs/motion.md) Active (`reduceMotion: true`) | Spatial tracks -> `Finish`; optical opacity fade `micro: 90ms`–`140ms` | `Replace` |

---

## 6. Authoritative Realization & Verification Rule

1. All token values in [`packages/ui-kit/tokens.js`](../../packages/ui-kit/tokens.js) (`export const motion = ...`) and `crates/cavetto-motion` (`SpringPreset`, `MotionTokens`) must share these exact constants via Clean Break.
2. Components must reference semantic motion tokens (`smooth`, `snappy`, `bouncy`, `interactive`) rather than ad-hoc hardcoded durations or spring numbers.
3. No runtime claim is valid until `cavetto-motion` (`M1`), `cavetto-gpui-host-renderer` (`M2`), deterministic virtual-clock replay (`M4`), `MotionEvaluator` (`M5`), and real Chrome WebGL2 / Native Xvfb acceptance (`M7`) pass.
