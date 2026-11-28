## Zerphyx Design System

Guia visual para manter a identidade e-sports agressiva de forma consistente.

> **Migração:** na v1 os tokens ficam em `ui/themes/tokens.py` e viram QSS em
> `ui/themes/styles.py`. Na v2 (Rust + Slint) eles passam para um
> `global Theme` em `crates/zerphyx-ui/ui/theme.slint`, com os **mesmos nomes e
> valores**. A Fase R4 do `MIGRATION.md` é um port 1:1: nenhuma cor, tamanho
> ou espaçamento muda na migração.

### Tema base

- **Background principal:** `bg_primary`
- **Superficie de cards:** `surface_card` e `surface_card_alt`
- **Cor de destaque principal (CTA):** `accent_primary`
- **Cor de estado ativo/desativacao:** `danger`

Tokens: `ui/themes/tokens.py` (v1) → `Theme` em `theme.slint` (v2).

No Slint, os nomes seguem a convenção da linguagem, com hífen no lugar do
sublinhado: `bg_primary` → `Theme.bg-primary`, `accent_primary_hover` →
`Theme.accent-primary-hover`.

### Tipografia

- **UI:** `font_ui`
- **Logs:** `font_mono`
- **Escala:** `size_xs`, `size_sm`, `size_md`, `size_lg`, `size_xl`

Evite definir tamanho de fonte diretamente nas telas; use o tema.

### Espacamento e proporcao

- Escala: `xs`, `sm`, `md`, `lg`, `xl`, `xxl`
- Raios: `sm`, `md`, `lg`, `xl`, `pill`

Use sempre os tokens de espaçamento e raio (`SPACING`/`RADIUS` na v1,
`Theme.spacing-*`/`Theme.radius-*` na v2) para manter ritmo visual uniforme.

### Componentes base

| Componente | v1 (PyQt6) | v2 (Slint) |
|---|---|---|
| `PrimaryButton` — normal: acento neon; ativo: danger | `ui/components/buttons.py` | `components/primary_button.slint` |
| `StatusBadge` — estados `default`, `info`, `warning`, `success` | `ui/components/status.py` | `components/status_badge.slint` |
| `Card` — container padrão para blocos de conteúdo | `ui/components/cards.py` | `components/card.slint` |
| `ToggleSwitch` — interruptor animado | `ui/components/toggle_switch.py` | `components/toggle_switch.slint` |
| `LogViewer` — logs com fonte mono | `ui/components/log_viewer.py` | `components/log_viewer.slint` |

Caminhos da v2 relativos a `crates/zerphyx-ui/ui/`.

### Regras de uso

1. Nao hardcodar cores em telas novas.
2. Evitar estilo inline fora de componentes base (`setStyleSheet` na v1,
   propriedades de cor/fonte soltas em `.slint` na v2).
3. Reutilizar componentes antes de criar novos widgets estilizados.
4. Manter assets de branding em `assets/imagens`.
5. Para novas telas, usar o tema global (`get_base_stylesheet()` na v1,
   `Theme` na v2) e os mesmos tokens.
6. A tela "Sobre" deve exibir a atribuição "Made with Slint" exigida pela
   licença gratuita do Slint.
