"""Design tokens visuais para a camada de UI."""

COLORS: dict[str, str] = {
    "bg_primary": "#060709",
    "bg_secondary": "#11141a",
    "bg_tertiary": "#171b22",
    "surface_card": "#0b0d11",
    "surface_card_alt": "#12161d",
    "surface_elevated": "#191e27",
    "accent_primary": "#c6ff00",
    "accent_primary_hover": "#d7ff42",
    "accent_primary_pressed": "#aad700",
    "accent_secondary": "#2d3618",
    "accent_shadow": "#87ad00",
    "danger": "#ff2357",
    "danger_hover": "#ff4f78",
    "danger_pressed": "#d81e49",
    "danger_shadow": "#9e1736",
    "text_primary": "#f1f5eb",
    "text_secondary": "#b9c59a",
    "text_muted": "#7e8a68",
    "text_disabled": "#5d674b",
    "border_soft": "#1b2028",
    "border_accent": "#2f391a",
    "state_info": "#c6ff00",
    "state_warning": "#ffba4b",
    "state_success": "#c6ff00",
}

TYPOGRAPHY: dict[str, str] = {
    "font_ui": "'Segoe UI', 'Inter', sans-serif",
    "font_mono": "'Cascadia Code', 'Consolas', monospace",
    "size_xs": "11px",
    "size_sm": "12px",
    "size_md": "13px",
    "size_lg": "15px",
    "size_xl": "28px",
}

SPACING: dict[str, int] = {
    "xs": 4,
    "sm": 8,
    "md": 12,
    "lg": 16,
    "xl": 24,
    "xxl": 32,
}

RADIUS: dict[str, int] = {
    "sm": 6,
    "md": 12,
    "lg": 18,
    "xl": 22,
    "pill": 32,
}

SIZES: dict[str, int] = {
    "window_min_width": 1024,
    "window_min_height": 720,
    "window_default_width": 1280,
    "window_default_height": 720,
    "sidebar_width": 240,
    "cta_height": 70,
    "logo_max_width": 156,
    "slogan_max_width": 220,
    "log_min_height": 270,
}

