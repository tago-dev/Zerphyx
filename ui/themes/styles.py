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
    #brandImage, #sloganImage {{
        background-color: transparent;
        border: none;
    }}
    #slogan {{
        font-size: {TYPOGRAPHY["size_sm"]};
        color: {COLORS["accent_primary"]};
        letter-spacing: 1px;
        background-color: transparent;
    }}
    #gameLabel {{
        font-size: {TYPOGRAPHY["size_sm"]};
        color: {COLORS["text_muted"]};
        padding: {SPACING["xs"]}px;
        min-height: 18px;
        background-color: transparent;
    }}
    #logTitle {{
        font-size: {TYPOGRAPHY["size_lg"]};
        font-weight: 500;
        color: {COLORS["accent_primary"]};
        letter-spacing: 0px;
        padding-left: 0px;
        background-color: transparent;
    }}
    #footer {{
        font-size: {TYPOGRAPHY["size_xs"]};
        color: {COLORS["accent_primary"]};
        letter-spacing: 1px;
        font-weight: 700;
        background-color: transparent;
    }}
    #navBar {{
        background-color: {COLORS["bg_secondary"]};
        border-right: 1px solid {COLORS["border_soft"]};
    }}
    #sidebarLogo, #logoContainer, #navBar QWidget, #navBar QLabel {{
        background-color: transparent;
        border: none;
    }}
    #navBtn {{
        font-size: {TYPOGRAPHY["size_sm"]};
        font-weight: 700;
        letter-spacing: 1px;
        color: {COLORS["text_muted"]};
        background-color: transparent;
        border: none;
        border-left: 3px solid transparent;
        padding: {SPACING["md"]}px {SPACING["xl"]}px;
        text-align: left;
    }}
    #navBtn:hover {{
        color: {COLORS["text_secondary"]};
        background-color: #171c12;
    }}
    #navBtnActive {{
        font-size: {TYPOGRAPHY["size_sm"]};
        font-weight: 700;
        letter-spacing: 1px;
        color: {COLORS["accent_primary"]};
        background-color: {COLORS["accent_secondary"]};
        border: none;
        border-left: 3px solid {COLORS["accent_primary"]};
        padding: {SPACING["md"]}px {SPACING["xl"]}px;
        text-align: left;
    }}
    #sidebarVersion {{
        font-size: {TYPOGRAPHY["size_xs"]};
        color: {COLORS["text_muted"]};
        font-weight: 600;
        letter-spacing: 1px;
        background-color: transparent;
    }}
    #sidebarSocials {{
        font-size: {TYPOGRAPHY["size_sm"]};
        color: {COLORS["text_muted"]};
        background-color: transparent;
    }}
    #sectionTitle {{
        font-size: {TYPOGRAPHY["size_sm"]};
        font-weight: 700;
        letter-spacing: 2px;
        color: {COLORS["accent_primary"]};
        background-color: transparent;
        padding-bottom: {SPACING["xs"]}px;
    }}
    #metricLabel {{
        font-size: {TYPOGRAPHY["size_xs"]};
        color: {COLORS["text_muted"]};
        background-color: transparent;
        font-family: {TYPOGRAPHY["font_mono"]};
    }}
    #metricValue {{
        font-size: {TYPOGRAPHY["size_xs"]};
        color: {COLORS["text_secondary"]};
        background-color: transparent;
        font-family: {TYPOGRAPHY["font_mono"]};
        font-weight: 600;
    }}
    #sessionId {{
        font-size: {TYPOGRAPHY["size_xs"]};
        color: {COLORS["text_secondary"]};
        background-color: transparent;
        font-family: {TYPOGRAPHY["font_mono"]};
        font-weight: 600;
    }}
    #compareKey {{
        font-size: {TYPOGRAPHY["size_xs"]};
        color: {COLORS["text_secondary"]};
        background-color: transparent;
        font-family: {TYPOGRAPHY["font_mono"]};
    }}
    #compareBefore {{
        font-size: {TYPOGRAPHY["size_xs"]};
        color: {COLORS["text_muted"]};
        background-color: transparent;
        font-family: {TYPOGRAPHY["font_mono"]};
    }}
    #compareArrow {{
        font-size: {TYPOGRAPHY["size_xs"]};
        color: {COLORS["border_accent"]};
        background-color: transparent;
    }}
    #compareAfter {{
        font-size: {TYPOGRAPHY["size_xs"]};
        color: {COLORS["accent_primary"]};
        background-color: transparent;
        font-family: {TYPOGRAPHY["font_mono"]};
        font-weight: 600;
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
