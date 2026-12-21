// Spec: docs/ui-kit/README.md, docs/design-system/TOKENS.md (CON-UI-KIT, CON-DESIGN-SYSTEM, CTR-UIK-ARCH-0.1, CTR-UIK-ADAPT-0.1)
/**
 * Cavetto Design System P1: Typed Architectural Geometric semantic tokens, scales, and StyleRecipe resolver.
 * Source of truth: docs/design-system/TOKENS.md (Warm White #F4F1EA, Graphite #272926, Soft Grey #B9BBB3, Sage Green #829D89, Warm Gold #D6A477, Grey Blue #869BB8).
 * Zero browser CSS/Tailwind runtime; resolves directly to Cavetto Host Contract props.
 */
export const themes = {
  dark: {
    background: "#1B1C1A",
    foreground: "#F4F1EA",
    card: "#272926",
    cardForeground: "#F4F1EA",
    popover: "#2F312E",
    popoverForeground: "#F4F1EA",
    primary: "#829D89",
    primaryHover: "#718D78",
    primaryForeground: "#1B1C1A",
    secondary: "#353733",
    secondaryHover: "#41443F",
    secondaryForeground: "#F4F1EA",
    muted: "#242623",
    mutedForeground: "#B9BBB3",
    accent: "#869BB8",
    accentForeground: "#1B1C1A",
    warning: "#D6A477",
    warningForeground: "#1B1C1A",
    errorText: "#F3918A",
    destructive: "#B5443E",
    destructiveHover: "#9E3934",
    destructiveForeground: "#F4F1EA",
    border: "#444741",
    input: "#1F201D",
    ring: "#829D89",
    backdrop: "#121311CC",
  },
  light: {
    background: "#F4F1EA",
    foreground: "#272926",
    card: "#FAF8F3",
    cardForeground: "#272926",
    popover: "#FFFFFF",
    popoverForeground: "#272926",
    primary: "#4E6B56",
    primaryHover: "#415B48",
    primaryForeground: "#F4F1EA",
    secondary: "#E6E2D8",
    secondaryHover: "#DCD7CA",
    secondaryForeground: "#272926",
    muted: "#ECE9E1",
    mutedForeground: "#585A55",
    accent: "#546D8E",
    accentForeground: "#F4F1EA",
    warning: "#B87D4B",
    warningForeground: "#1B1C1A",
    errorText: "#9E3934",
    destructive: "#B5443E",
    destructiveHover: "#9E3934",
    destructiveForeground: "#F4F1EA",
    border: "#C8C7C0",
    input: "#FFFFFF",
    ring: "#4E6B56",
    backdrop: "#27292699",
  },
};

/** UI Kit export `scales`. */
export const scales = {
  radius: { none: 0, sm: 2, md: 4, lg: 6, full: 9999 },
  spacing: { 0: 0, 1: 4, 2: 8, 3: 12, 4: 16, 6: 24, 8: 32 },
  fontSize: { xs: 11, sm: 13, base: 14, lg: 16, xl: 20 },
  borderWidth: { none: 0, hairline: 1, focus: 2 },
};

export type ThemeName = keyof typeof themes;
export type ButtonVariant = "default" | "secondary" | "destructive" | "outline" | "ghost";
export type ButtonSize = "sm" | "md" | "lg";

export interface ButtonRecipeInput {
  variant?: ButtonVariant | undefined;
  size?: ButtonSize | undefined;
  theme?: string | undefined;
}

export interface ButtonStateRecipe {
  background?: string;
  opacity?: number;
}

export interface ButtonRecipe {
  variant: ButtonVariant;
  size: ButtonSize;
  background: string;
  color: string;
  borderColor?: string;
  borderWidth?: number;
  padding: number;
  fontSize: number;
  radius: number;
  stateRecipes: Record<string, ButtonStateRecipe>;
}

/** UI Kit primitive for the `resolveTheme` component. */
export function resolveTheme(theme?: string) {
  return theme === "light" ? themes.light : themes.dark;
}

/** UI Kit primitive for the `resolveButtonRecipe` component. */
export function resolveButtonRecipe({ variant = "default", size = "md", theme = "dark" }: ButtonRecipeInput = {}): ButtonRecipe {
  const t = resolveTheme(theme);
  const variantStyles: Record<ButtonVariant, Omit<ButtonRecipe, "variant" | "size" | "padding" | "fontSize" | "radius">> = {
    default: {
      background: t.primary,
      color: t.primaryForeground,
      stateRecipes: {
        hover: { background: t.primaryHover },
        pressed: { opacity: 0.85 },
      },
    },
    secondary: {
      background: t.secondary,
      color: t.secondaryForeground,
      stateRecipes: {
        hover: { background: t.secondaryHover },
        pressed: { opacity: 0.85 },
      },
    },
    destructive: {
      background: t.destructive,
      color: t.destructiveForeground,
      stateRecipes: {
        hover: { background: t.destructiveHover },
        pressed: { opacity: 0.85 },
      },
    },
    outline: {
      background: "transparent",
      borderColor: t.border,
      borderWidth: 1,
      color: t.foreground,
      stateRecipes: {
        hover: { background: t.muted },
        pressed: { opacity: 0.8 },
      },
    },
    ghost: {
      background: "transparent",
      color: t.foreground,
      stateRecipes: {
        hover: { background: t.muted },
        pressed: { opacity: 0.8 },
      },
    },
  };
  const sizeStyles: Record<ButtonSize, { padding: number; fontSize: number; radius: number }> = {
    sm: { padding: 6, fontSize: scales.fontSize.xs, radius: scales.radius.sm },
    md: { padding: 10, fontSize: scales.fontSize.sm, radius: scales.radius.md },
    lg: { padding: 14, fontSize: scales.fontSize.base, radius: scales.radius.lg },
  };
  return {
    variant,
    size,
    ...(variantStyles[variant] || variantStyles.default),
    ...(sizeStyles[size] || sizeStyles.md),
  };
}

/** UI Kit primitive for the `resolveCardRecipe` component. */
export function resolveCardRecipe(theme: string = "dark") {
  const t = resolveTheme(theme);
  return {
    background: t.card,
    color: t.cardForeground,
    borderColor: t.border,
    borderWidth: 1,
    radius: scales.radius.lg,
    padding: scales.spacing[4],
    gap: scales.spacing[3],
  };
}

/** UI Kit export `motion`. */
export const motion = {
  spring: {
    smooth: { preset: "smooth", durationMs: 500, bounce: 0.0, mass: 1.0 },
    snappy: { preset: "snappy", durationMs: 380, bounce: 0.15, mass: 1.0 },
    bouncy: { preset: "bouncy", durationMs: 500, bounce: 0.30, mass: 1.0 },
    interactive: { preset: "interactive", durationMs: 150, bounce: 0.14, mass: 1.0 },
    default: { preset: "default", durationMs: 450, bounce: 0.05, mass: 1.0 },
  },
  decay: {
    normal: { rate_per_ms: 0.998, stop_velocity_threshold: 1.0 },
    fast: { rate_per_ms: 0.990, stop_velocity_threshold: 1.0 },
  },
  rubberBand: { coefficient: 0.55 },
  duration: {
    instant: 0,
    micro: 90,
    compact: 180,
    standard: 280,
    emphasized: 420,
    reducedCrossfadeMax: 140,
  },
  easing: {
    linear: [0.0, 0.0, 1.0, 1.0],
    standard: [0.2, 0.0, 0.0, 1.0],
    easeIn: [0.42, 0.0, 1.0, 1.0],
    easeOut: [0.0, 0.0, 0.58, 1.0],
    easeInOut: [0.42, 0.0, 0.58, 1.0],
  },
  reduceMotion: {
    crossfadeMaxMs: 140,
    allowOpacity: true,
    allowColor: true,
    suppressSpatialDisplacement: true,
  },
};
