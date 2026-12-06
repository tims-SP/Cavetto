/**
 * U1 Design System: Typed base-nova semantic tokens, scales, and StyleRecipe resolver.
 * Zero browser CSS/Tailwind runtime; resolves directly to Cavetto Host Contract props.
 */
export const themes = {
  dark: {
    background: "#0f172a",
    foreground: "#f8fafc",
    card: "#1e293b",
    cardForeground: "#f8fafc",
    popover: "#1e293b",
    popoverForeground: "#f8fafc",
    primary: "#2563eb",
    primaryForeground: "#ffffff",
    secondary: "#334155",
    secondaryForeground: "#f8fafc",
    muted: "#1e293b",
    mutedForeground: "#94a3b8",
    accent: "#38bdf8",
    accentForeground: "#0f172a",
    destructive: "#ef4444",
    destructiveForeground: "#ffffff",
    border: "#475569",
    input: "#0f172a",
    ring: "#38bdf8",
  },
  light: {
    background: "#ffffff",
    foreground: "#0f172a",
    card: "#f8fafc",
    cardForeground: "#0f172a",
    popover: "#ffffff",
    popoverForeground: "#0f172a",
    primary: "#1d4ed8",
    primaryForeground: "#ffffff",
    secondary: "#e2e8f0",
    secondaryForeground: "#0f172a",
    muted: "#f1f5f9",
    mutedForeground: "#64748b",
    accent: "#0284c7",
    accentForeground: "#ffffff",
    destructive: "#dc2626",
    destructiveForeground: "#ffffff",
    border: "#cbd5e1",
    input: "#ffffff",
    ring: "#0284c7",
  },
};

export const scales = {
  radius: { none: 0, sm: 4, md: 6, lg: 10, full: 9999 },
  spacing: { 0: 0, 1: 4, 2: 8, 3: 12, 4: 16, 6: 24, 8: 32 },
  fontSize: { xs: 11, sm: 13, base: 14, lg: 16, xl: 20 },
};

export function resolveButtonRecipe({ variant = "default", size = "md", theme = "dark" } = {}) {
  const t = themes[theme] || themes.dark;
  const variantStyles = {
    default: {
      background: t.primary,
      color: t.primaryForeground,
      stateRecipes: {
        hover: { background: "#1d4ed8" },
        pressed: { opacity: 0.85 },
      },
    },
    secondary: {
      background: t.secondary,
      color: t.secondaryForeground,
      stateRecipes: {
        hover: { background: "#475569" },
        pressed: { opacity: 0.85 },
      },
    },
    destructive: {
      background: t.destructive,
      color: t.destructiveForeground,
      stateRecipes: {
        hover: { background: "#dc2626" },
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
  const sizeStyles = {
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

export function resolveCardRecipe(theme = "dark") {
  const t = themes[theme] || themes.dark;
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
