"""Stylesheets centrais da interface."""

from ui.themes.tokens import COLORS, RADIUS, SPACING, TYPOGRAPHY


def get_base_stylesheet() -> str:
    """Retorna o stylesheet base do app."""
    return f"""
    QMainWindow {{
        background-color: {COLORS["bg_primary"]};
    }}
    QWidget {{
        background-color: {COLORS["bg_primary"]};
        color: {COLORS["text_primary"]};
        font-family: {TYPOGRAPHY["font_ui"]};
    }}
    #rootContainer {{
        background-color: transparent;
    }}
    #headerCard {{
        background-color: transparent;
        border: none;
        border-radius: {RADIUS["xl"]}px;
    }}
    #title {{
        font-size: {TYPOGRAPHY["size_xl"]};
        font-weight: 700;
        color: {COLORS["accent_primary"]};
        letter-spacing: 3px;
    }}
    #version {{
        font-size: {TYPOGRAPHY["size_xs"]};
        color: {COLORS["accent_primary"]};
        letter-spacing: 1px;
        font-weight: 700;
    }}
    #slogan {{
        font-size: {TYPOGRAPHY["size_sm"]};
        color: {COLORS["accent_primary"]};
        letter-spacing: 1px;
    }}
    #gameLabel {{
        font-size: {TYPOGRAPHY["size_sm"]};
        color: {COLORS["text_muted"]};
        padding: {SPACING["xs"]}px;
        min-height: 18px;
    }}
    #logTitle {{
        font-size: {TYPOGRAPHY["size_lg"]};
        font-weight: 500;
        color: {COLORS["accent_primary"]};
        letter-spacing: 0px;
        padding-left: 0px;
    }}
    #footer {{
        font-size: {TYPOGRAPHY["size_xs"]};
        color: {COLORS["accent_primary"]};
        letter-spacing: 1px;
        font-weight: 700;
    }}
    QScrollBar:vertical {{
        width: {SPACING["sm"]}px;
        background: {COLORS["bg_secondary"]};
        border-radius: {RADIUS["sm"]}px;
    }}
    QScrollBar::handle:vertical {{
        background: {COLORS["border_accent"]};
        border-radius: {RADIUS["sm"]}px;
    }}
    QScrollBar::add-line:vertical,
    QScrollBar::sub-line:vertical {{
        height: 0px;
    }}
    """
