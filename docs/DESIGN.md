## Zerphyx Design System

Guia visual para manter a identidade e-sports agressiva de forma consistente.

### Tema base

- **Background principal:** `bg_primary`
- **Superficie de cards:** `surface_card` e `surface_card_alt`
- **Cor de destaque principal (CTA):** `accent_primary`
- **Cor de estado ativo/desativacao:** `danger`

Todos os tokens ficam em `ui/themes/tokens.py`.

### Tipografia

- **UI:** `font_ui`
- **Logs:** `font_mono`
- **Escala:** `size_xs`, `size_sm`, `size_md`, `size_lg`, `size_xl`

Evite definir `font-size` diretamente nas telas; use o tema.

### Espacamento e proporcao

- Escala: `xs`, `sm`, `md`, `lg`, `xl`, `xxl`
- Raios: `sm`, `md`, `lg`, `xl`, `pill`

Use sempre `SPACING` e `RADIUS` para manter ritmo visual uniforme.

### Componentes base

- `PrimaryButton` (`ui/components/buttons.py`)
  - Estado normal: acento neon
  - Estado ativo: danger
- `StatusBadge` (`ui/components/status.py`)
  - Estados: `default`, `info`, `warning`, `success`
- `Card` (`ui/components/cards.py`)
  - Container padrao para blocos de conteudo
- `LogViewer` (`ui/components/log_viewer.py`)
  - Padrao para logs com fonte mono

### Regras de uso

1. Nao hardcodar cores em telas novas.
2. Evitar `setStyleSheet` inline fora de componentes base.
3. Reutilizar componentes antes de criar novos widgets estilizados.
4. Manter assets de branding em `assets/imagens`.
5. Para novas telas, aplicar `get_base_stylesheet()` e usar os mesmos tokens.
