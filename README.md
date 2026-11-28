<p align="center"><img src="docs/icone.png" width="96" alt="ícone do prompt3d"></p>

<h1 align="center">prompt3d</h1>

<p align="center">Gere modelos 3D prontos para impressão a partir de texto e imagens, usando IA.<br>
Exporta <b>3MF</b> e <b>STL</b>, que abrem direto no <b>Bambu Studio</b>.</p>

![Interface do prompt3d com o preview 3D de uma cantoneira gerada a partir de um esboço](docs/interface.jpg)

- **Descreva ou mostre o objeto:** "suporte de parede para fone com 2 furos M4", uma foto, um esboço ou um desenho técnico com cotas.
- **Modelos direto da imagem, sem IA:** o contorno de um logo ou desenho vira uma peça extrudada (silhueta), e uma foto vira uma litofania ou uma placa em relevo.
- **Preview 3D interativo:** gire, aproxime e veja a peça sobre a mesa da sua impressora, em escala.
- **Peças válidas para impressão:** a IA descreve a geometria; o app gera a malha, verifica se ela é fechada e se cabe na impressora e, se houver problema, pede a correção à IA automaticamente.
- **Edição por texto:** "aumente os furos para M5", "deixe a base 10 mm mais larga".
- **Anote o modelo para mostrar o que mudar:** numere peças, circule regiões e desenhe setas sobre a vista 3D, e peça "aumente a peça 2 em 5 mm" ou "faça um furo onde está a seta".
- **Abra e edite STL e 3MF existentes:** abra um arquivo (inclusive projetos do Bambu Studio), veja medidas e volume, e altere com prompts: "faça um furo de 5 mm no centro", "adicione uma aba com furo para parafuso", "corte 2 mm da base".
- **Modelo de IA configurável:** Claude Sonnet 5.5 por padrão, com modelo (Sonnet, Opus, Haiku ou Fable) e esforço escolhidos ao lado do botão de enviar; também aceita outros modelos Claude e qualquer API compatível com OpenAI (OpenAI, OpenRouter, Ollama, LM Studio…).

---

## Sumário

- [Instalação no Windows](#instalação-no-windows)
- [Instalação no macOS e Linux](#instalação-no-macos-e-linux)
- [Configurar a chave da API](#configurar-a-chave-da-api)
- [Como usar](#como-usar)
- [Modelos a partir de imagens](#modelos-a-partir-de-imagens)
- [Abrir e editar STL e 3MF](#abrir-e-editar-stl-e-3mf)
- [Configuração](#configuração)
- [Gerar o instalador do Windows](#gerar-o-instalador-do-windows)
- [Desenvolvimento](#desenvolvimento)

---

## Instalação no Windows

Requisitos: **Windows 10 ou 11 (64 bits)** e conexão com a internet.

### Com o instalador (recomendado)

1. Abra a [versão mais recente](https://github.com/rodginez/3-DI/releases/latest) e, em **Assets**, baixe `prompt3d-<versão>-setup.exe`. O instalador não fica na lista de arquivos do código, só em Releases. Se preferir, [gere o instalador](#gerar-o-instalador-do-windows) você mesmo.
   - Opcional: confira se o download chegou inteiro. No PowerShell, rode `Get-FileHash .\prompt3d-<versão>-setup.exe` e compare o resultado com o `SHA256SUMS.txt` da mesma release.
2. Execute o instalador. Ele **não pede permissão de administrador**: instala só para o seu usuário, em `%LOCALAPPDATA%\Programs\prompt3d`.
3. Se o Windows mostrar **"O Windows protegeu o computador"** (SmartScreen), clique em **Mais informações → Executar assim mesmo**. O aviso aparece porque o instalador ainda não tem assinatura digital.
4. Escolha se quer um atalho na Área de Trabalho e conclua. O atalho também fica no **Menu Iniciar → prompt3d**.
5. Abra o **prompt3d**. O navegador abre com a interface e, na primeira vez, pede a [chave da API](#configurar-a-chave-da-api).

> A janela preta (console) que abre junto é o servidor local do app. Mantenha-a aberta enquanto usa o prompt3d; fechá-la encerra o app.

**Onde ficam os arquivos**

| O quê | Onde |
|---|---|
| Programa | `%LOCALAPPDATA%\Programs\prompt3d` |
| Modelos gerados (3MF, STL, cena) | `Documentos\prompt3d` |
| Configuração e chave da API | `%APPDATA%\prompt3d` |

**Desinstalar:** em *Configurações → Aplicativos → Aplicativos instalados → prompt3d → Desinstalar* (ou pelo atalho "Desinstalar prompt3d" no Menu Iniciar). Os modelos e a configuração são mantidos; apague as pastas acima se quiser removê-los.

### Versão portátil (sem instalar)

Baixe `prompt3d-<versão>-windows-x64.zip` em **Assets**, na mesma página da [versão mais recente](https://github.com/rodginez/3-DI/releases/latest), extraia em qualquer pasta e abra `prompt3d.exe`.

---

## Instalação no macOS e Linux

O app é compilado a partir do código-fonte.

1. Instale o Rust (1.86 ou mais recente): https://rustup.rs
   ```bash
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
   ```
2. Clone o repositório e instale:
   ```bash
   git clone https://github.com/rodginez/3-DI.git
   cd 3-DI
   cargo install --path .
   ```
   O executável `prompt3d` vai para `~/.cargo/bin` (que o rustup já coloca no `PATH`).
3. Abra a interface:
   ```bash
   prompt3d
   ```

Para só compilar, sem instalar: `cargo build --release` (o binário fica em `target/release/prompt3d`).

---

## Configurar a chave da API

O prompt3d usa a API da Anthropic (Claude). Crie uma chave em **[platform.claude.com](https://platform.claude.com) → API Keys** (ela começa com `sk-ant-`). Cada geração é cobrada pela Anthropic conforme o uso; uma peça típica custa poucos centavos de dólar.

Escolha **uma** das formas:

- **Pela interface (mais simples):** abra o app, cole a chave no aviso que aparece e clique em **Salvar**. Para trocar ou remover depois, use *Configurações do modelo de IA → Chave da API*.
  A chave fica só no seu computador (`credentials.toml` na pasta de configuração) e nunca é enviada à página.
- **Por variável de ambiente** (tem prioridade sobre a chave salva):
  - macOS/Linux: adicione ao `~/.zshrc` ou `~/.bashrc`:
    ```bash
    export ANTHROPIC_API_KEY="sk-ant-..."
    ```
  - Windows (PowerShell):
    ```powershell
    setx ANTHROPIC_API_KEY "sk-ant-..."
    ```
    Depois feche e abra o app de novo.

> Nunca compartilhe a chave nem a coloque em arquivos do projeto. Se ela vazar, revogue-a no Console e crie outra.

---

## Como usar

### Interface gráfica

Abra o app (atalho no Windows, ou `prompt3d` no terminal). Ele abre no navegador, em `http://127.0.0.1:7878`.

1. **Gerar:** descreva o objeto, com medidas se tiver, e/ou **anexe imagens** (botão *Anexar imagem*, arrastar e soltar, ou colar com Ctrl/⌘+V; até 4). Clique em **Gerar modelo**.
2. **Visualizar:** arraste para girar, use a rolagem para aproximar e o botão direito para mover. Os botões *Iso / Frente / Lado / Topo / Enquadrar / Mesa / Girar / Arestas / Aramado* ajudam na inspeção.
3. **Ajustar:** na aba **Editar modelo**, peça mudanças ("furos de 5 mm", "cantos chanfrados").
   - **Anotar:** clique em **Anotar** (barra do visualizador). Use **Número** para numerar peças, **Círculo** para marcar uma região, **Seta** para apontar um local e **Caneta** para desenhar à mão livre (um traço fechado marca a região de dentro). Descreva a mudança citando as marcas ("aumente a peça 1 em 10 mm", "alargue o rasgo circulado") e clique em **Aplicar alteração**.
   - As marcas ficam presas ao modelo: acompanham ao girar (ferramenta **Girar**, ou os botões de vista), aproximar (rolagem) e mover (botão direito). Elas saem com **Limpar**, **Desfazer**, ao desligar o **Anotar** ou quando o modelo é regerado (a anotação continua ligada para marcar a peça nova).
   - Ao aplicar, a vista atual com as marcas vai como imagem para a IA, junto com a posição de cada marca na peça, em mm. Marcas do outro lado da peça aparecem esmaecidas.
   - **Desfazer alteração:** o botão na barra do visualizador (ou Ctrl/⌘+Z) volta ao modelo de antes da última alteração; ele vira **Refazer alteração** (Ctrl/⌘+Shift+Z) para reaplicá-la. Vale para a última alteração; todos os modelos da sessão também ficam no histórico.
4. **Modelo e esforço:** abaixo do texto, escolha o modelo Claude (Sonnet 5.5 equilibrado, Opus 5.5 mais capaz, Haiku 5.5 rápido e barato, Fable 5.2 o mais capaz e mais caro) e o esforço (de baixo a máximo). Mais esforço costuma dar peças melhores, mas demora e custa mais. A escolha fica salva e também aparece em *Configurações*.
5. **Abrir um modelo existente:** clique em **Abrir STL / 3MF** (ou arraste o arquivo para a barra lateral) e depois peça as mudanças na aba **Editar modelo**. Veja [Abrir e editar STL e 3MF](#abrir-e-editar-stl-e-3mf).
6. **Imprimir:** clique em **Baixar 3MF** (ou STL) e abra no Bambu Studio. Os arquivos também são salvos automaticamente em `Documentos/prompt3d`.

Dicas para bons resultados:
- Dê as medidas principais e o uso da peça ("para parafuso M4", "encaixe em tubo de 25 mm").
- Em esboços e desenhos técnicos, escreva as cotas na imagem; o texto prevalece sobre a imagem.
- O app modela peças funcionais (suportes, caixas, ganchos, adaptadores, puxadores, vasos). Formas orgânicas, como personagens e rostos, ficam simplificadas.

### Linha de comando

```bash
# gerar a partir de texto
prompt3d generate "cubo de 20 mm com furo passante de 5 mm"

# gerar a partir de imagem (com ou sem texto)
prompt3d generate --image esboco.png "30 mm de largura"

# alterar um modelo gerado (cada geração salva um .scene.json)
prompt3d edit cubo_com_furo.scene.json "aumente o furo para 8 mm"

# abrir e editar um STL/3MF existente
prompt3d info suporte.stl
prompt3d edit suporte.stl "faça um furo passante de 6 mm no centro da base"

# modelos direto da imagem, sem IA (veja a seção abaixo)
prompt3d from-image logo.png --size 50 --thickness 3
prompt3d from-image foto.jpg -m litofania --size 100

# converter uma cena ou um STL/3MF em 3MF/STL sem usar IA
prompt3d render examples/vaso.json -f stl
prompt3d render peca.stl -o peca.3mf

# outras opções
prompt3d generate "..." --model claude-opus-5-5 --printer a1mini -o peca.3mf
prompt3d --help
```

---

## Modelos a partir de imagens

Ao anexar uma imagem na interface, escolha em **"Como usar a imagem"**:

| Modo | O que faz | Bom para | Usa IA? |
|---|---|---|---|
| **IA interpreta** | O Claude analisa a imagem e modela a peça com primitivas, usando as cotas da imagem ou do texto. | Fotos de peças, esboços, desenhos técnicos. | Sim |
| **Silhueta** | O contorno da imagem vira uma peça extrudada, com furos internos preservados. | Logos, chaveiros, placas recortadas, cortadores de biscoito, gabaritos. | Não |
| **Relevo / litofania** | Os tons de cinza viram espessura. **Litofania:** escuro = mais grosso, para ver contra a luz. **Relevo:** claro = mais alto. | Litofanias para luminárias, placas com relevo de fotos. | Não |

Os modos **Silhueta** e **Relevo** são calculados no seu computador: não precisam da chave da API, não têm custo e dão sempre o mesmo resultado. Use uma imagem por vez. A imagem continua anexada depois de gerar, para você ajustar os parâmetros e gerar de novo.

**Silhueta**
- Use um desenho escuro em fundo claro ou um PNG com fundo transparente. Para desenho claro em fundo escuro, marque **Inverter**.
- Parâmetros: *maior lado* (mm), *espessura* (mm) e *limiar* de claro/escuro (0–255, automático por padrão).
- O resultado é uma cena comum: dá para continuar na aba **Editar modelo** com a IA ("adicione um furo de 4 mm para chaveiro no topo").

**Relevo / litofania**
- Parâmetros: *maior lado* (mm), *espessura mínima* e *máxima* (padrão 0,8–3 mm), *moldura* (mm) e *inverter*.
- Litofania: imprima em filamento branco, com preenchimento 100%, de preferência em pé. Fica ainda melhor com camadas finas (0,12 mm).
- Fotos com bom contraste dão os melhores resultados.

Na linha de comando:

```bash
prompt3d from-image logo.png                                   # silhueta, 60 mm, 4 mm de espessura
prompt3d from-image logo.png --size 40 --thickness 2.4 --invert
prompt3d from-image foto.jpg -m litofania --size 120 --border 4
prompt3d from-image foto.jpg -m relevo --min 1.5 --max 4 --border 0
```

---

## Abrir e editar STL e 3MF

Na interface, clique em **Abrir STL / 3MF** ou arraste o arquivo para a barra lateral. O app:

1. **Lê o arquivo:** STL binário ou texto, e 3MF, inclusive projetos do Bambu Studio com vários objetos. Os objetos são combinados num só modelo.
2. **Mostra o modelo** no preview, com dimensões, volume, número de triângulos e avisos (malha aberta, normais invertidas, modelo que não cabe na mesa).
3. **Abre a aba Editar modelo** para você pedir mudanças em texto:
   - "faça um furo passante de 5 mm no centro"
   - "adicione uma aba de 20 × 10 × 3 mm com furo para parafuso M4 na lateral"
   - "corte 2 mm da base para ela ficar plana"
   - "reduza para 80% e espelhe"
   - "divida ao meio na altura e deixe só a parte de baixo"

**Como funciona a edição:** o modelo importado entra na cena como uma peça pronta. A IA não altera os triângulos originais: ela combina o modelo com formas novas, somando material, abrindo furos e rasgos, cortando, escalando, girando ou espelhando. Para entender a forma, a IA recebe as medidas do modelo e uma imagem com quatro vistas (isométrica, frente, lateral e topo), com grade em milímetros. Cada edição gera um novo modelo no histórico, e dá para encadear várias edições.

Limitações:
- **Cores, materiais e configurações de impressão** de um projeto 3MF não são importados, só a geometria.
- **Malhas abertas ou com defeitos** podem gerar furos e cortes imperfeitos. O app avisa quando a malha original não é fechada.
- **Modelos muito detalhados**, com centenas de milhares de triângulos, abrem normalmente, mas as edições demoram mais.
- **STL não tem unidade.** O app assume milímetros. Se a peça aparecer minúscula, provavelmente o arquivo está em polegadas: peça "escale 25,4×".

Os arquivos enviados ficam em `Documentos/prompt3d/importados`, porque as cenas editadas apontam para eles.

Na linha de comando:

```bash
prompt3d info projeto.3mf                     # dimensões, volume, malha fechada?, cabe na mesa?
prompt3d info peca.stl --views vistas.png     # salva as vistas que a IA recebe
prompt3d edit peca.stl "adicione 4 furos M3 nos cantos" -o peca_furada.3mf
prompt3d edit peca_furada.scene.json "aumente os furos para M4"   # continua editando
prompt3d render peca.stl -o peca.3mf          # converte STL em 3MF
```

---

## Configuração

Crie o arquivo de configuração com os valores padrão e edite-o:

```bash
prompt3d config init   # cria o arquivo
prompt3d config show   # mostra a configuração em uso (chave mascarada)
```

Local do arquivo: `%APPDATA%\prompt3d\config.toml` (Windows) ou `~/.config/prompt3d/config.toml` (macOS/Linux). Um `prompt3d.toml` na pasta atual tem prioridade.

```toml
[ai]
provider = "anthropic"          # "anthropic" ou "openai" (qualquer API compatível)
model    = "claude-sonnet-5-5"  # ex.: claude-opus-5-5, claude-haiku-5-5
# effort = "high"               # low | medium | high | xhigh | max
attempts = 3                    # tentativas de geração + correção automática

[output]
printer  = "x1c"                # x1c, x1e, p1s, p1p, p2s, a1, a1mini, h2d
segments = 64                   # suavidade das curvas

[printers.minha]                # impressora personalizada (mm)
size = [220, 220, 250]
```

**Usar outro provedor**, por exemplo um modelo local no Ollama:

```toml
[ai]
provider = "openai"
model    = "qwen2.5-coder:32b"
base_url = "http://localhost:11434/v1"
```

Também é possível escolher provedor, modelo, impressora e resolução direto na interface, em *Configurações do modelo de IA e da impressão*.

---

## Gerar o instalador do Windows

Funciona em macOS, Linux ou Windows (WSL); só precisa de **Docker**:

```bash
./packaging/windows/build.sh
```

O script compila o `prompt3d.exe` de forma cruzada (Rust + MinGW-w64) dentro de um contêiner e cria, com NSIS:

- `dist/prompt3d-<versão>-setup.exe`: instalador
- `dist/prompt3d-<versão>-windows-x64.zip`: versão portátil

A versão vem do campo `version` do `Cargo.toml`. A primeira execução baixa a imagem do Rust (~1,5 GB); as seguintes levam cerca de 1 minuto.

O instalador é feito com o [NSIS](https://nsis.sourceforge.io) (Nullsoft Scriptable Install System), e não com o Windows Installer da Microsoft (`.msi`). O arquivo `packaging/windows/installer.nsi` é o script-fonte do instalador; o usuário final recebe só o `setup.exe` compilado.

### Publicar uma versão

A pasta `dist/` não é versionada (está no `.gitignore`); os arquivos de distribuição vão para o GitHub como **Release**. Depois de gerar o build e enviar o commit da versão:

```bash
V=0.4.0   # mesma versão do Cargo.toml
cd dist
shasum -a 256 prompt3d-$V-setup.exe prompt3d-$V-windows-x64.zip > SHA256SUMS.txt
gh release create v$V --title "prompt3d $V" --notes "..." \
  prompt3d-$V-setup.exe prompt3d-$V-windows-x64.zip SHA256SUMS.txt
```

Use `--prerelease` enquanto a versão não tiver sido testada no Windows; depois, `gh release edit v$V --prerelease=false --latest` a marca como versão final. O link [versão mais recente](https://github.com/rodginez/3-DI/releases/latest) só considera versões finais.

---

## Desenvolvimento

```bash
cargo test             # testes unitários (geometria, validação, exportação, clientes de IA)
cargo run -- ui        # interface em modo de desenvolvimento
cargo run -- schema    # JSON Schema da linguagem de cena
```

Como funciona: a IA **não gera triângulos**. Ela descreve a peça numa linguagem de cena em JSON (primitivas, transformações e operações booleanas, no estilo OpenSCAD). O app converte essa descrição em malha com um motor CSG próprio, valida o resultado e exporta 3MF/STL. Exemplos de cena ficam em [`examples/`](examples).

A especificação completa (arquitetura, linguagem de cena, API local, segurança e empacotamento) está em [`specs.md`](specs.md).

```
src/
  main.rs        linha de comando
  ui.rs, ui/     interface gráfica (servidor local + página com three.js)
  pipeline.rs    geração com autocorreção
  llm/           clientes Anthropic e compatível com OpenAI
  scene.rs       linguagem de cena: schema, validação, avaliação
  geometry/      CSG, primitivas, malha
  export/        3MF e STL
packaging/windows/   instalador (Docker, NSIS, ícone)
```
