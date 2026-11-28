# Estudo de migração do Zerphyx para Rust

> Status: **estudo concluído, documentação convertida (Fase R0) e núcleo em
> Rust implementado (Fase R1, falta rodar a CI no Linux).
> Próximo passo: Fase R2 (plataforma Win32).**
> Data: novembro de 2026.

---

## 1. O que existe hoje

O repositório não tem uma aplicação, tem **duas**, em estágios diferentes:

| | v1 — Python | v2 — C++20 (em andamento) |
|---|---|---|
| Situação | **É o que roda e é distribuído hoje** | Fases 0 e 1 concluídas, Fase 2 quase concluída |
| Tamanho | ~8.400 linhas (6.000 + 2.400 de testes) | ~7.600 linhas (4.400 + 3.200 de testes) |
| UI | PyQt6 (Widgets + QSS gerado por tokens) | ainda não existe (Fase 4) |
| Testes | 164 testes pytest | ~99 casos Catch2 (unit, platform, crash) |
| Instalador | PyInstaller + Inno Setup (`build.bat`, `installer.iss`) | WiX planejado (Fase 5) |

### 1.1 v1 em Python — o que o app faz

- **Modo Competitivo** (um clique), com três perfis: `standard`, `ultra`, `custom`.
  Cada perfil liga ou desliga: prioridade do processo do jogo, timer de alta
  resolução, plano de energia Alto Desempenho, serviços a desativar
  (`SysMain`, `WSearch`, `DiagTrack`, `MapsBroker`) e tweaks de registro.
- **Tweaks de registro**: 7 de caminho fixo (MMCSS, `Win32PrioritySeparation`)
  e 2 por adaptador de rede (`TcpAckFrequency`, `TCPNoDelay`).
- **Detecção de jogos** (13 executáveis em `policy/policy.toml`) por WMI,
  com fallback de polling a cada 5 s. Perfil por jogo: ao abrir o jogo, troca
  para o perfil dele; ao fechar, volta ao perfil global.
- **Sessão em disco** (`%APPDATA%\Zerphyx\state\session_*.json`, com hash
  SHA-256) e **recuperação** na próxima abertura se a sessão ficou `active`.
- **Limpeza**: `%TEMP%`, `C:\Windows\Temp`, Prefetch, Lixeira, cache do
  Windows Update, cache de miniaturas.
- **Dashboard**: CPU/RAM ao vivo, histórico de sessões, antes/depois.
- **Configurações**: iniciar com o Windows (chave `Run` do HKCU, `--minimized`),
  perfil global, perfil custom, perfil por jogo.
- **Bandeja do sistema** (tray), fechar minimiza para a bandeja.
- Roda **inteiro como administrador** (pede UAC ao abrir).

Camadas: `domain/` (entidades, portas, `ZerphyxOptimizer`, `SafetyValidator`),
`application/` (casos de uso, `RecoveryManager`, controller),
`infrastructure/` (adaptadores Windows via `subprocess`, `winreg`, `psutil`,
`ctypes`, WMI), `ui/` (PyQt6).

### 1.2 v2 em C++ — o que já foi construído

A v2 não é uma tradução da v1; é um redesenho que corrige três defeitos
estruturais (detalhados em `ARCHITECTURE.md`):

1. **Domínio dependia da infraestrutura** → `zerphyx-core` sem Win32, sem I/O,
   compilado também no Linux como prova.
2. **Estado de rollback só na memória** → *journal* write-ahead (`.zjl`, CRC32C
   por registro), gravado com `FlushFileBuffers` **antes** da primeira mudança.
3. **App inteiro elevado** → serviço `LocalSystem` faz as mudanças; UI sem UAC
   conversa por named pipe.

Já pronto em C++: o modelo `Mutation` (6 tipos), `Transaction` (6 fases:
plan → capture → persist → apply → verify → commit, com rollback),
`PolicyEngine`, `SafetyValidator`, codec do journal, `RecoveryManager` com
recuperação pessimista e `resume`, os 4 casos de uso, fakes de todas as
portas, adaptadores Win32 de energia, timer, processo, serviço e registro,
journal em arquivo, e um harness que mata o processo em cada fronteira de
mutação e verifica a restauração.

Falta: watcher ETW, ACL de `%ProgramData%\Zerphyx`, IPC, serviço, CLI, UI,
instalador.

---

## 2. Conclusão principal do estudo

**A migração para Rust deve portar o design da v2 (C++), e não traduzir a v1
(Python) linha a linha.**

A v1 tem os três defeitos estruturais e os bugs da seção 3. O C++ já resolveu
tudo isso e acumulou lições que custaram caro para aprender: recuperação
pessimista (`may_be_live`), o único `mark(Verified)` que pode falhar sem
abortar, CRC que não cobre o prefixo de tamanho, `CREATE_NEW` em vez de
`CREATE_ALWAYS`, serviços como duas mutações em vez de uma, `resume` para a
recuperação não reverter a mesma sessão para sempre. Cada uma tem teste de
regressão em C++, e esses testes viram a especificação dos testes em Rust.

Papel de cada código na migração:

| Código | Papel |
|---|---|
| Python v1 | Continua sendo o app distribuído até o corte. É a referência de **comportamento visível** (o que a UI mostra, quais perfis existem, o que a limpeza faz). |
| C++ v2 | É a referência de **design e de testes**. É portado para Rust e removido quando o Rust atingir paridade. |
| `policy/policy.toml` | Continua sendo a fonte única de verdade, lida pelo Rust. |

### Sobre "mais rápido e mais leve"

O que Rust melhora de verdade aqui:

- **Memória e tamanho**: Python + PyQt6 empacotado pelo PyInstaller ocupa
  centenas de MB instalado e ~100 MB de RAM. Em Rust, o serviço deve ficar em
  poucos MB e a UI em ~10–30 MB de RAM, dependendo do framework.
- **Inicialização**: de segundos (interpretador + Qt) para instantânea.
- **Segurança de memória**: o serviço roda como `LocalSystem` e lê dados vindos
  de um pipe. Em C++, um bug de memória ali vira escalada de privilégio; em Rust
  safe, não. É o argumento mais forte para Rust em relação ao C++.
- **Arquitetura garantida pelo compilador**: se `zerphyx-core` não declara a
  dependência do crate `windows` no `Cargo.toml`, ele não consegue chamar Win32.
  Isso é mais simples e mais forte que as travas de CMake atuais.
- **Erros que não podem ser ignorados**: o C++ encontrou um `mark(Verified)`
  descartado em silêncio. Em Rust, `Result` não usado já gera aviso, e
  `#![deny(unused_must_use)]` transforma em erro de compilação.

O que Rust **não** muda: o tempo das otimizações em si (são chamadas ao
Windows) e o ganho em FPS. O produto continua o mesmo; muda a base.

---

## 3. Problemas encontrados na v1 durante o estudo

Nenhum foi corrigido. Ficam registrados porque o design em Rust precisa
evitá-los, e alguns afetam quem usa a v1 hoje.

### Alta gravidade

1. **Escalada de privilégio pela recuperação.** `RecoveryManager` lê
   `%APPDATA%\Zerphyx\state\session_*.json` — pasta que qualquer processo do
   usuário pode gravar — e "restaura" os valores de registro e os tipos de
   início de serviço que estiverem lá, rodando como administrador. Hive, chave
   e valor vêm do arquivo. O hash SHA-256 não protege: não tem chave, qualquer
   um recalcula. Um programa sem privilégio pode forjar uma sessão `active` e,
   na próxima abertura do Zerphyx, gravar o que quiser em `HKLM` ou desativar
   serviços. *Em Rust*: journal em `%ProgramData%` com ACL (já planejado) e,
   além disso, a recuperação só aceita alvos que estejam na tabela de política
   (o C++ ainda não faz essa segunda checagem).

2. **Falha no Windows em português.** `ServiceAdapter` decide se o serviço
   existe, se "not started" ou se "already running" procurando textos em inglês
   na saída do `sc.exe`, que é traduzida. Num Windows pt-BR, um serviço ausente
   ou já parado gera erro, o que faz o perfil `ultra` falhar e executar rollback.
   *Em Rust*: API do SCM, sem `sc.exe`.

3. **Timer de alta resolução não afeta o jogo.** Desde o Windows 10 2004, a
   Microsoft documenta que `timeBeginPeriod` deixou de ser global: vale para o
   processo que chamou. O Zerphyx chama no próprio processo, então o jogo não
   ganha nada. No Windows 11, nem isso é garantido com a janela minimizada (o
   Zerphyx fica na bandeja). O mesmo vale para `NtSetTimerResolution` no C++.
   É um "no-op verificado", como os quatro já listados em
   `docs/POLICY_AUDIT.md`, e precisa entrar nessa auditoria.

### Média gravidade

4. **Prioridade restaurada no processo errado.** A recuperação restaura
   prioridade por PID. Depois de um crash ou reinício, o PID pode pertencer a
   outro processo. *Em Rust*: mutação de prioridade guarda PID + nome do
   executável + horário de criação do processo, e a reversão confere os três.
5. **Troca de perfil por jogo ignora erros.** Em `optimize_game_process` e
   `handle_game_stopped`, os resultados de restaurar e reaplicar perfis são
   descartados, e o snapshot da sessão não é atualizado. Um crash nesse
   momento perde o estado. *Em Rust*: cada troca de perfil é uma transação.
6. **Arquivo de sessão corrompido impede o app de abrir.** `load_latest_active`
   faz `json.loads` sem tratamento de erro; o `main` captura e sai com código 1.
7. **Modo competitivo e reinício.** Serviços desativados e tweaks de registro
   sobrevivem ao reinício; prioridade e timer não. Não há regra definida para o
   que acontece com uma sessão ativa depois de reiniciar o PC. Precisa de uma
   decisão de produto antes do serviço em Rust.

### Baixa gravidade / observações

8. `TimerAdapter` marca como ativo mesmo quando `timeBeginPeriod` falha.
9. `Minecraft = javaw.exe` dá prioridade alta a qualquer programa Java.
10. A **limpeza** não é uma `Mutation`: não é reversível nem passa pelo
    journal, o que contraria a regra "toda mudança é uma Mutation". Limpar a
    Prefetch costuma deixar a próxima abertura dos programas mais lenta, e
    apagar o cache do Windows Update com o serviço rodando pode quebrar uma
    atualização em andamento. Precisa de decisão: manter, restringir ou separar
    da parte transacional.
11. `ui/components/stat_card.py` está vazio.
12. `pyproject.toml` diz versão `1.0.0`; `settings.py` diz `0.1.0`.

---

## 4. Arquitetura proposta em Rust

Mesma arquitetura da v2, com cada alvo CMake virando um crate de um
*workspace* Cargo.

```
zerphyx/
├── Cargo.toml                 # workspace
├── policy/policy.toml         # inalterado
├── crates/
│   ├── zerphyx-core/          # domínio + aplicação. Zero dependências.
│   │                          #   #![forbid(unsafe_code)]. Testado no Linux.
│   ├── zerphyx-platform/      # adaptadores Win32. Único lugar com `unsafe`.
│   ├── zerphyx-ipc/           # protocolo do pipe (serde + JSON)
│   ├── zerphyx-testkit/       # fakes de todas as portas (dev-dependency)
│   ├── zerphyxd/              # serviço Windows (LocalSystem)
│   ├── zerphyx-cli/           # cliente de linha de comando
│   └── zerphyx-ui/            # Zerphyx.exe, sem UAC
├── installer/                 # WiX (MSI)
└── docs/
```

Regra de dependências, garantida pelo `Cargo.toml` de cada crate:

```
zerphyx-ui ─┐                    ┌─ zerphyxd ──► zerphyx-core ◄── zerphyx-platform
            ├──► zerphyx-ipc ◄───┤
zerphyx-cli ┘                    └─ (também usa platform)
```

- `zerphyx-core` não declara nenhuma dependência → não consegue chamar Win32
  nem fazer I/O. A CI compila e testa ele no Linux.
- `zerphyx-ui` e `zerphyx-cli` dependem só de `zerphyx-ipc` → não conseguem
  tocar no registro.

### 4.1 Correspondência C++ → Rust

| C++ v2 | Rust |
|---|---|
| `MutationValue = variant<monostate, u32, string, vector<string>>` | `enum MutationValue { Absent, Dword(u32), Str(String), MultiStr(Vec<String>) }` |
| `IMutationAdapter`, `IJournal`, `ILogSink`, `IClock`... | `trait`s no `zerphyx-core` |
| `ActionResult` | mantido para relatório; operações falíveis internas usam `Result<T, Error>` |
| `[[nodiscard]]` | `#[must_use]` + `#![deny(unused_must_use)]` |
| RAII de `HANDLE`/`HKEY` | tipos com `Drop` em `zerphyx-platform` |
| `tests/fakes/fakes.hpp` | crate `zerphyx-testkit` |
| Catch2 | `#[test]`; `proptest` para o codec (truncamento em todo byte) |
| `crc32c` próprio | mantido próprio no core (sem dependências) |
| `std::string` UTF-8 no domínio | `String` (já é UTF-8); UTF-16 só na fronteira Win32 |

### 4.2 Crates externos previstos

| Necessidade | Crate | Onde |
|---|---|---|
| Win32 (energia, processo, registro, tokens, pipe, WinVerifyTrust) | `windows` (oficial da Microsoft) | platform |
| Serviço Windows e SCM | `windows-service` | platform, zerphyxd |
| Detecção de jogos por ETW | `ferrisetw` (fallback: polling via Toolhelp) | platform |
| Ler `policy.toml` | `serde` + `toml` | platform |
| Protocolo IPC | `serde` + `serde_json` | ipc |
| Logs (arquivo rotativo 10 MB × 5 + Event Log) | `tracing` + rotação por tamanho | zerphyxd |
| CLI | `clap` | zerphyx-cli |
| CPU/RAM no dashboard | `sysinfo` (só leitura, não exige privilégio) | zerphyx-ui |
| Ícone na bandeja | `tray-icon` | zerphyx-ui |

O journal em arquivo pode ser quase todo Rust seguro: `File` da biblioteca
padrão não tem buffer, `OpenOptions::create_new(true)` equivale a `CREATE_NEW`,
`custom_flags(FILE_FLAG_WRITE_THROUGH)` está disponível, e `File::sync_all()`
chama `FlushFileBuffers`.

### 4.3 Endurecimento do binário

| C++ (`SECURITY.md`) | Rust |
|---|---|
| `/guard:cf` | `-C control-flow-guard` |
| `/CETCOMPAT` | argumento de link `/CETCOMPAT` |
| `/DYNAMICBASE /HIGHENTROPYVA /NXCOMPAT` | já é o padrão do alvo `x86_64-pc-windows-msvc` |
| `/Qspectre /sdl` | sem equivalente direto; compensado por código seguro |
| — | `-C target-feature=+crt-static`: dispensa instalar o VC++ Redistributable |
| Authenticode | continua obrigatório (o serviço verifica a assinatura do cliente) |

---

## 5. Decisões

**Tomadas em novembro de 2026:** C++ portado para Rust e removido após a
paridade; UI em **Slint**; instalador **WiX (MSI)**; documentação principal
mantida em **inglês**. As decisões 4, 5 e 6 continuam em aberto, com o prazo
indicado.

| # | Decisão | Recomendação |
|---|---|---|
| 1 | Destino do código C++ | Portar o C++ para Rust e removê-lo quando o Rust atingir paridade. Manter três implementações não se sustenta. |
| 2 | Framework da UI | **Slint**: nativo, leve, permite reproduzir o visual neon/escuro atual com componentes próprios. Licença gratuita para apps desktop exige atribuição ("Made with Slint"). Alternativas: **egui** (mais simples, licença MIT, visual de ferramenta) e **Tauri** (porta o QSS para CSS quase direto e já gera instalador, mas usa WebView2 e consome mais RAM — contraria o "mais leve"). |
| 3 | Instalador | **WiX (MSI)**: registra o serviço, aplica ACL em `%ProgramData%`, para o serviço e reverte otimizações ativas antes de desinstalar. O Inno Setup atual não faz isso de forma limpa. |
| 4 | Comportamento após reiniciar (problema 7) | Decisão de produto; pode ficar para a fase do serviço. |
| 5 | Limpeza (problema 10) | Decisão de produto; pode ficar para a fase da UI. |
| 6 | Tweaks sem efeito (`POLICY_AUDIT.md` + timer) | Manter o adiamento atual: paridade primeiro, mudanças de política depois, como mudança separada. |

---

## 6. Plano de migração para Rust

Mesmo princípio do `MIGRATION.md` atual: ordem por risco, a v1 continua
distribuível até o corte, e o journal à prova de crash é provado antes de
qualquer tela.

| Fase | Conteúdo | Saída |
|---|---|---|
| **R0 — Documentação** ✅ | Converter `ARCHITECTURE.md`, `MIGRATION.md`, `README.md`, `CONTRIBUTING.md`, `SECURITY.md`, `docs/DESIGN.md`, `docs/POLICY_AUDIT.md` e os comentários do `policy.toml` para Rust. | Documentação descreve o alvo em Rust. |
| **R1 — Core** | Workspace Cargo, `zerphyx-core`, `zerphyx-testkit`, portar os testes unitários do C++ (codec, transação, política, segurança, recuperação, casos de uso). | `cargo test -p zerphyx-core` verde no Windows e no Linux. |
| **R2 — Plataforma** | Journal em arquivo, adaptadores (energia → timer → processo → serviço → registro), watcher ETW, ACL. Portar os testes de plataforma e o harness de crash. | Matar o processo em cada fronteira de mutação e restaurar o estado idêntico. |
| **R3 — Serviço + IPC + CLI** | `zerphyxd`, pipe com DACL e verificação de assinatura, `zerphyx-cli`. | `zerphyx-cli activate competitive` faz uma transação completa pelo serviço. |
| **R4 — UI** | `zerphyx-ui` com paridade visual com a v1: início, dashboard, limpeza, configurações, bandeja. | Abre sem UAC e faz tudo o que a v1 faz. |
| **R5 — Instalador e corte** | MSI com WiX, migração de `%APPDATA%\Zerphyx\state` para `%ProgramData%`, assinatura, teste de desinstalação limpa. Remoção do Python e do C++. | Instalador único; repositório só em Rust. |

Ambiente verificado nesta máquina: Rust 1.99.1 (`stable-x86_64-pc-windows-msvc`)
e CMake estão instalados. **Python não está instalado** (os testes da v1 não
rodam localmente; só na CI). WiX e Inno Setup não estão instalados.
