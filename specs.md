# prompt3d — Especificação

Aplicação escrita em Rust, com interface gráfica e linha de comando, que recebe uma descrição em linguagem
natural ("um suporte de celular com ângulo de 60°, 80 mm de largura") e/ou imagens de referência e gera um modelo 3D
pronto para impressão, num arquivo que o **Bambu Studio** (Bambu Lab) abre diretamente.

## 1. Objetivos

| # | Objetivo |
|---|----------|
| O1 | Gerar um modelo 3D sólido (manifold, "watertight") a partir de um prompt de texto. |
| O2 | Exportar em formato padrão aceito pelo Bambu Studio: **3MF** (padrão) e **STL** (opcional). |
| O3 | Permitir configurar o modelo de IA usado (provedor, modelo, chave, endpoint, parâmetros). |
| O4 | Usar **Claude Sonnet 5.5** (`claude-sonnet-5-5`, API da Anthropic) como padrão. |
| O5 | Validar o resultado (geometria e volume de impressão) e, em caso de erro, devolver o erro à IA para que ela corrija, automaticamente. |
| O6 | Oferecer uma interface gráfica com **preview 3D interativo** (girar, aproximar, mover) do objeto gerado. |
| O7 | Aceitar **imagens de referência** (foto, esboço, desenho técnico) como entrada, com ou sem texto. |
| O9 | Derivar modelos **diretamente dos pixels** de uma imagem, sem IA: silhueta extrudada e relevo/litofania. |
| O10 | **Abrir STL e 3MF** existentes (inclusive projetos do Bambu Studio), mostrar suas medidas e **editá-los por prompts**. |
| O8 | Distribuir como **aplicativo instalável no Windows** (instalador `.exe`), além de macOS/Linux via linha de comando. |

### Fora de escopo (v1)

- Fatiamento (slicing), geração de G-code ou envio para a impressora.
- Geração de malhas orgânicas/escultura (personagens, rostos). O foco são peças
  mecânicas/funcionais descritas por geometria construtiva.
- Modelos multicoloridos/multimaterial (pode vir numa v2 usando a extensão de materiais do 3MF).

## 2. Visão geral da arquitetura

```
 prompt ──► [Pipeline] ──► [Provedor de IA] ──► JSON da cena (CSG)
                │                                    │
                │           ◄── erro de validação ───┤  (até N tentativas)
                ▼                                    ▼
          [Validador da cena] ──► [Motor CSG / malha] ──► [Pós-processamento]
                                                              │
                                                              ▼
                                                [Exportador 3MF | STL] ──► arquivo
```

A IA **não gera triângulos**. Ela descreve o objeto numa linguagem de cena declarativa
(primitivas + transformações + operações booleanas, no estilo OpenSCAD) em JSON. O programa,
de forma determinística, converte essa cena em malha. Motivos:

- LLMs são bons em raciocínio geométrico paramétrico, mas péssimos em listar milhares de vértices coerentes.
- A cena é pequena, legível, editável à mão e reaproveitável (`render`, `edit`).
- A validação dá mensagens de erro precisas que a IA consegue corrigir.

## 3. Interface de linha de comando

Binário: `prompt3d`.

```
prompt3d                                   # sem argumentos: abre a interface gráfica (= prompt3d ui)
prompt3d generate ["<prompt>"] [--image <arquivo>]... [opções]   # gera a partir de texto e/ou imagens
prompt3d edit <cena.json|modelo.stl|modelo.3mf> "<instrução>" [--image <arquivo>]...  # altera via IA
prompt3d render <cena.json|modelo.stl|modelo.3mf> [opções]   # converte em 3MF/STL, sem IA
prompt3d info <cena.json|modelo.stl|modelo.3mf> [--views vistas.png] [--printer p]   # medidas e checagens
prompt3d from-image <imagem> [-m silhueta|litofania|relevo] [--size mm] [--thickness mm] [--threshold 0-255]
                    [--invert] [--min mm] [--max mm] [--border mm] [--resolution mm]   # modelo direto da imagem, sem IA
prompt3d ui [--port 7878] [--out-dir <dir>] [--no-open]   # interface gráfica com preview 3D (padrão: Documentos/prompt3d)
prompt3d config init                        # cria o arquivo de configuração padrão
prompt3d config show                        # mostra a configuração efetiva (chave mascarada)
prompt3d schema                             # imprime o JSON Schema da cena
```

Opções comuns (`generate`, `edit`, `render`):

| Opção | Padrão | Descrição |
|-------|--------|-----------|
| `-o, --output <arquivo>` | derivado do nome do modelo (`<nome>.3mf`) | Caminho de saída. |
| `-f, --format <3mf\|stl>` | `3mf` (ou inferido pela extensão de `-o`) | Formato do arquivo. |
| `--printer <perfil>` | `x1c` | Perfil de impressora (define o volume de impressão). |
| `--segments <n>` | `64` | Resolução de círculos/curvas (segmentos por volta). |
| `--save-scene <arquivo>` | `<saída>.scene.json` | Onde salvar a cena gerada. `--no-save-scene` desativa. |
| `--no-center` | — | Não centralizar o modelo na mesa. |

Opções de IA (`generate`, `edit`) — sobrescrevem o arquivo de configuração:

| Opção | Descrição |
|-------|-----------|
| `--provider <anthropic\|openai>` | Provedor de IA. |
| `--model <id>` | ID do modelo (ex.: `claude-opus-5-5`, `gpt-5`, `llama3.1`). |
| `--base-url <url>` | Endpoint da API (útil para Ollama, OpenRouter, proxies). |
| `--effort <low\|medium\|high\|xhigh\|max>` | Esforço de raciocínio (apenas Anthropic). |
| `--max-tokens <n>` | Limite de tokens de saída. |
| `--attempts <n>` | Máximo de tentativas de geração/correção (padrão `3`). |
| `-v, --verbose` | Mostra a cena gerada, uso de tokens e detalhes de validação. |

Códigos de saída: `0` sucesso; `1` erro de uso/configuração; `2` falha da IA (rede, API, recusa);
`3` não foi possível obter uma cena válida após todas as tentativas.

## 4. Configuração

### 4.1 Precedência

`flags da CLI` > `variáveis de ambiente` > `arquivo de configuração` > `padrões embutidos`.

### 4.2 Arquivo

Procurado em ordem: `--config <arquivo>`, `./prompt3d.toml` e o arquivo do usuário:
`%APPDATA%\prompt3d\config.toml` no Windows; `$XDG_CONFIG_HOME/prompt3d/config.toml` ou `~/.config/prompt3d/config.toml` nos demais.

```toml
[ai]
provider    = "anthropic"            # "anthropic" | "openai" (qualquer API compatível com OpenAI)
model       = "claude-sonnet-5-5"
# base_url  = "https://api.anthropic.com"
api_key_env = "ANTHROPIC_API_KEY"    # nome da variável de ambiente que contém a chave
max_tokens  = 32000
timeout_secs = 600
# effort    = "high"                 # Anthropic: low | medium | high | xhigh | max (omitido = padrão do modelo)
fallbacks   = true                   # Anthropic: fallback de recusa no servidor, nos modelos que suportam
structured_output = true             # força a saída no JSON Schema da cena, quando suportado
attempts    = 3

[output]
format   = "3mf"
segments = 64
center   = true
printer  = "x1c"

# Perfis de impressora adicionais/personalizados (mm)
[printers.minha]
size = [220, 220, 250]
```

### 4.3 Variáveis de ambiente

| Variável | Efeito |
|----------|--------|
| `PROMPT3D_PROVIDER`, `PROMPT3D_MODEL`, `PROMPT3D_BASE_URL`, `PROMPT3D_EFFORT` | Sobrescrevem os campos de `[ai]`. |
| `ANTHROPIC_API_KEY` | Chave padrão para o provedor `anthropic`. |
| `OPENAI_API_KEY` | Chave padrão para o provedor `openai`. |

A chave nunca é gravada no arquivo de configuração nem impressa (`config show` mostra apenas `sk-ant-…abcd`).
Ordem de busca: variável de ambiente (`api_key_env`) e, se ausente, `credentials.toml` no diretório do usuário
(ao lado do `config.toml`), arquivo gravado **somente** quando o usuário informa a chave na interface
(permissão 600 em Unix; no Windows, `%APPDATA%` já é restrito ao usuário). A interface permite alterar e remover a chave
e nunca recebe nenhum caractere da chave: só se ela existe e de onde vem (variável de ambiente ou arquivo). Para provedores locais (ex.: Ollama), a chave é opcional.

### 4.4 Perfis de impressora embutidos

| Perfil | Volume (X × Y × Z, mm) |
|--------|------------------------|
| `x1c`, `x1e`, `p1s`, `p1p`, `p2s`, `a1` | 256 × 256 × 256 |
| `a1mini` | 180 × 180 × 180 |
| `h2d` | 350 × 320 × 325 |

## 5. Provedores de IA

Interface comum:

```rust
trait ModelProvider {
    fn complete(&self, req: &CompletionRequest) -> Result<Completion, ProviderError>;
}
// CompletionRequest: system prompt, mensagens (user/assistant), JSON Schema da cena
// Completion: texto (JSON), modelo que respondeu, tokens de entrada/saída
```

### 5.1 Anthropic (padrão)

- Endpoint `POST {base_url}/v1/messages`, cabeçalhos `x-api-key`, `anthropic-version: 2026-10-21`,
  `content-type: application/json`. Rust não tem SDK oficial; a integração é HTTP direto.
- Modelo padrão: `claude-sonnet-5-5`.
- **Streaming (SSE)** sempre ligado: evita timeouts em respostas longas e permite mostrar progresso.
  O cliente acumula os `text_delta` dos blocos `text`, lê `stop_reason` de `message_delta` e trata eventos `error`.
- **Thinking**: o parâmetro `thinking` é omitido (Sonnet 5.5 usa raciocínio adaptativo por padrão).
  Não se envia `temperature`/`top_p`/`top_k` (rejeitados pela versão de API usada).
- **Esforço**: se configurado, enviado como `output_config.effort`.
- **Saída estruturada**: `output_config.format = {type: "json_schema", schema: <schema da cena>}`
  garante JSON válido no formato da cena. Desativável (`structured_output = false`) para modelos que não suportam;
  nesse caso o JSON é extraído do texto (inclusive de blocos ```json).
- **Recusas**: para modelos que suportam fallback no servidor (`claude-sonnet-5-5`, `claude-opus-5-5`,
  `claude-opus-5`, `claude-fable-5-1`, `claude-fable-5-2`) e `fallbacks = true`, envia
  `fallbacks: "default"` com o cabeçalho `anthropic-beta: server-side-fallback-2026-07-01`.
  Se a resposta final ainda tiver `stop_reason: "refusal"`, o erro é exibido com a categoria (`stop_details.category`).
- `stop_reason: "max_tokens"` → erro sugerindo aumentar `--max-tokens`.
- Erros HTTP: 429/5xx/529 e falhas de conexão são repetidos até 2 vezes com backoff exponencial
  (respeitando `retry-after`); 400/401/403/404 falham imediatamente com a mensagem da API.

### 5.2 Compatível com OpenAI

Para usar outros modelos (OpenAI, OpenRouter, Ollama, LM Studio, vLLM…).

- Endpoint `POST {base_url}/chat/completions` (padrão `https://api.openai.com/v1`), `Authorization: Bearer <chave>`.
- Saída estruturada via `response_format: {type: "json_schema", json_schema: {name, schema, strict: true}}`
  quando `structured_output = true`; caso contrário, extração do JSON do texto.
- Sem streaming na v1.

### 5.3 Imagens de referência

- Formatos: PNG, JPEG, GIF, WEBP (detectados pelo conteúdo, não pela extensão); até 4 imagens por pedido;
  até 5 MB por imagem em base64.
- Anthropic: blocos `image` com `source.type = "base64"`, **antes** do texto na mensagem do usuário.
  OpenAI-compatível: partes `image_url` com data URL.
- As imagens vão só na primeira mensagem; nas rodadas de autocorreção o histórico é reenviado inteiro.
- Na interface, a página reduz a imagem para no máximo 1568 px no maior lado (JPEG, fundo branco) antes de enviar.
- Sem texto, o pedido padrão é "modelar o objeto da imagem". O prompt de sistema orienta: reproduzir forma, proporções
  e elementos funcionais; usar cotas escritas na imagem ou no texto (o texto prevalece); sem escala, estimar
  um tamanho realista e declarar as medidas assumidas na descrição; várias imagens = vistas do mesmo objeto.

### 5.4 Modelos derivados da imagem (sem IA) — `src/imaging.rs`

Decodificação com a crate `image` (PNG, JPEG, GIF, WEBP). Na interface, a imagem é enviada como PNG de até 1024 px,
preservando a transparência. Exige exatamente uma imagem.

**Silhueta** → gera uma **cena** (portanto renderizável, salva e editável pela IA):
1. Redimensiona para 512 px no maior lado; luminância composta sobre branco.
2. Máscara: se ≥ 1% da imagem for transparente, usa o canal alfa; senão, limiar de luminância (Otsu automático
   ou informado), com o escuro como cheio. `invert` troca cheio e vazio.
3. *Marching squares* com interpolação subpixel e borda vazia (todos os contornos fecham); ambiguidades resolvidas pela média do centro.
4. Descarta laços com menos de 6 px² e mantém no máximo os 400 maiores.
5. Profundidade de aninhamento por ponto-em-polígono: par = contorno externo, ímpar = furo; cada furo pertence ao contorno imediatamente externo.
6. Douglas–Peucker (tolerância 0,35 px, aumentada até ≤ 400 pontos por laço e reduzida se surgir auto-interseção).
7. Escala para que o maior lado meça `size` mm. Cada contorno externo vira `extrude` (altura = `thickness`), e seus furos
   viram `extrude` mais altos (−1 a `thickness`+1) subtraídos via `difference`; várias partes vão para uma `union`.
- Padrões: `size` 60 mm, `thickness` 4 mm.

**Relevo / litofania** → gera **malha** diretamente (sem cena; não editável pela IA):
1. Grade com `size / resolution` pontos no maior lado (máx. 700); `resolution` padrão 0,3 mm.
2. Espessura por ponto: `min + (max − min) · f`, com `f = 1 − luminância` (litofania) ou `f = luminância` (relevo); `invert` troca.
   Moldura de `border` mm com espessura máxima.
3. Topo: 2 triângulos por célula. Laterais: um quadrilátero por segmento do contorno. Fundo: leque a partir do centro.
   A malha é fechada por construção.
- Padrões: `size` 100 mm, `min` 0,8 mm, `max` 3 mm, `border` 3 mm.

## 6. Linguagem da cena (contrato IA ↔ programa)

JSON **plano** (sem recursão — exigência da saída estruturada): uma lista de nós referenciados por `id`.
Todas as medidas em **milímetros** e ângulos em **graus**. Eixo Z para cima; a mesa de impressão é o plano Z = 0.

```json
{
  "name": "suporte_celular",
  "description": "Suporte de celular inclinado a 60° com rebaixo para cabo.",
  "root": "final",
  "nodes": [
    { "id": "base",   "op": "box",      "dims": [80, 70, 5],  "points": [], "children": [],
      "center": false, "translate": [0, 0, 0], "rotate": [0, 0, 0], "scale": [1, 1, 1] },
    { "id": "furo",   "op": "cylinder", "dims": [4, 4, 20],   "points": [], "children": [],
      "center": true,  "translate": [40, 35, 0], "rotate": [0, 0, 0], "scale": [1, 1, 1] },
    { "id": "final",  "op": "difference", "dims": [], "points": [], "children": ["base", "furo"],
      "center": false, "translate": [0, 0, 0], "rotate": [0, 0, 0], "scale": [1, 1, 1] }
  ]
}
```

### 6.1 Campos de cada nó (todos obrigatórios)

| Campo | Tipo | Uso |
|-------|------|-----|
| `id` | string | Identificador único. |
| `op` | enum | Primitiva ou operação (tabela abaixo). |
| `dims` | número[] | Dimensões; significado depende de `op`. |
| `points` | [x, y][] | Perfil 2D para `extrude`/`revolve`; vazio nos demais. |
| `children` | string[] | IDs filhos para operações booleanas e `group`; vazio nas primitivas. |
| `center` | bool | Centraliza a primitiva na origem (como no OpenSCAD). |
| `translate`, `rotate`, `scale` | [x, y, z] | Transformação aplicada ao nó: escala → rotação (X, depois Y, depois Z) → translação. |

### 6.2 Operações

| `op` | `dims` | Observações |
|------|--------|-------------|
| `box` | `[x, y, z]` | Sem `center`: canto em (0,0,0). |
| `cylinder` | `[r_base, r_topo, altura]` | Raios diferentes = cone/tronco. Sem `center`: base em Z = 0. |
| `sphere` | `[raio]` | Sempre centrada na origem. |
| `torus` | `[raio_maior, raio_menor]` | No plano XY, centrado na origem. |
| `extrude` | `[altura]` ou `[altura, torção°, escala_topo]` | Extrusão linear do polígono `points` (plano XY) ao longo de Z. Aceita polígonos côncavos. |
| `revolve` | `[]` ou `[ângulo°]` | Revolve o perfil `points` (x = raio ≥ 0, y = altura) em torno de Z. Padrão 360°. |
| `union` | `[]` | União dos filhos. |
| `difference` | `[]` | Primeiro filho menos todos os demais. |
| `intersection` | `[]` | Interseção dos filhos. |
| `group` | `[]` | Agrupa filhos para aplicar uma transformação comum (equivale a `union`). |

| `mesh` | `[]` | Malha importada (STL/3MF) indicada no campo `mesh`. Só existe em cenas com `sources` (seção 6.5). |

### 6.3 Regras de validação (antes de gerar malha)

1. `id`s únicos; `root` existe; todos os `children` existem; sem ciclos.
2. Quantidade de `dims`/`points`/`children` compatível com `op`; dimensões > 0 (exceto `r_topo` de cilindro, que pode ser 0).
3. Perfis com ≥ 3 pontos, área ≠ 0, sem auto-interseção; em `revolve`, x ≥ 0.
4. Escalas ≠ 0; números finitos.
5. Nós não alcançáveis a partir de `root` geram aviso (não erro).

### 6.4 Regras de validação (depois de gerar malha)

1. Malha não vazia e volume > 0.
2. Cabe no volume da impressora selecionada (após centralizar). Se não couber → erro devolvido à IA.
3. Avisos (não bloqueiam): paredes/peças muito finas (dimensão do bounding box < 0,8 mm),
   modelo muito pequeno (< 2 mm), malha com arestas não-manifold residuais.

### 6.5 Malhas importadas (STL/3MF) — `src/import.rs`

Uma cena pode ter o campo de nível superior `sources` (nome → arquivo de origem), que **não** faz parte do que a IA gera:
o programa o preserva entre edições e o remove da cena enviada à IA (não expõe caminhos locais). Nós `op = "mesh"` usam o
campo extra `mesh` com o nome da malha. A malha é **normalizada** ao ser carregada: caixa delimitadora centrada em X/Y na
origem e base em z = 0; as transformações do nó valem normalmente (escalar, girar, espelhar com escala negativa).

- **Leitura**: STL binário e ASCII (detecção pelo tamanho/conteúdo); 3MF via ZIP + XML (`quick-xml`): modelo principal
  indicado em `_rels/.rels`, objetos com malha ou `components` (inclusive em outros arquivos via `p:path`, como nos
  projetos do Bambu Studio), transformações 3×4 dos componentes e itens do `<build>`, unidades (`micron` … `meter`),
  itens `printable="0"` e objetos de suporte ignorados. Todos os itens são combinados num único modelo.
  Limites: 3 milhões de triângulos; 1 GB descompactado por arquivo interno.
- **Correções**: solda de vértices; triângulos degenerados descartados; orientação invertida (volume negativo) corrigida.
- **Avisos**: malha aberta, modelo muito pequeno (provável unidade errada), muitos triângulos, cores/materiais/configurações
  não importados, modelo maior que a mesa (na importação é aviso; nas edições volta a ser erro devolvido à IA).
- **Edição por IA**: quando a cena tem malhas, o esquema JSON ganha a operação `mesh` e o campo `mesh`; o prompt de sistema
  ganha uma seção sobre malhas importadas (não editar triângulos; usar união/diferença/interseção e transformações;
  sobreposição ≥ 0,5 mm; agrupar cortadores numa só diferença). A mensagem de edição traz as medidas de cada malha e da
  cena atual, e uma **imagem com quatro vistas** (isométrica, frente, lateral direita, topo) gerada por um rasterizador
  por software (`src/render.rs`: z-buffer, sombreamento, silhuetas e quinas, grade em mm com rótulos e eixos coloridos).
- **Onde ficam os arquivos**: na CLI, `sources` guarda o caminho absoluto do arquivo (ou relativo à pasta da cena); na
  interface, o arquivo enviado é gravado em `<saída>/importados/<nome>-<hash>.<ext>` e `sources` guarda só esse nome
  (o servidor recusa caminhos).

## 7. Prompt de sistema

O prompt de sistema (fixo, em inglês para máxima aderência do modelo) contém:

- Papel: engenheiro de CAD especializado em peças para impressão FDM.
- Especificação completa da linguagem de cena (seção 6), com exemplos.
- Volume de impressão da impressora alvo.
- Boas práticas de FDM: base plana apoiada em Z = 0, evitar balanços > 45° sem necessidade,
  paredes ≥ 1,2 mm, folgas de encaixe de 0,2–0,4 mm, furos para parafusos padrão (M3 = 3,4 mm etc.),
  sobrepor levemente (0,01–0,1 mm) peças unidas e estender cortadores além da superfície para evitar faces coincidentes.
- Instrução para responder **somente** com o JSON da cena.

O prompt do usuário é enviado como mensagem `user`. Em `edit`, a mensagem inclui a cena atual e a instrução de alteração
e, se a cena tiver malhas importadas, as medidas e a imagem de vistas (seção 6.5).

## 8. Laço de geração e autocorreção

```
mensagens = [user: prompt]
para tentativa em 1..=attempts:
    resposta = provedor.complete(system, mensagens, schema)
    cena     = parse(resposta)            → erro? anexa e continua
    validar(cena)                         → erro? anexa e continua
    malha    = csg(cena)                  → erro/vazia? anexa e continua
    checar_malha(malha, impressora)       → erro? anexa e continua
    sucesso → exporta
mensagens += [assistant: resposta, user: "A cena tem os seguintes problemas: …. Corrija e responda com a cena completa."]
```

Erros de rede/API/recusa **não** entram no laço de correção (encerram com código 2).

## 9. Motor geométrico

- **Representação**: polígonos convexos planares com `f64`.
- **Booleanas**: CSG por árvore BSP (algoritmo clássico do csg.js, portado para Rust),
  implementado no próprio projeto, sem dependências externas de geometria.
- **Booleanas em malhas grandes** (`csg_large.rs`, quando um operando tem > 1500 polígonos, ex.: STL importado): a BSP
  degenera em superfícies com muitas faces (custo quadrático). Nesse caso cada polígono é fragmentado só pelos planos dos
  triângulos do outro sólido que realmente o cruzam (grade espacial uniforme) e cada fragmento é classificado por
  lançamento de raio (paridade, com repetição em casos rasantes) ou como coplanar (mesma orientação / oposta), seguindo as
  regras do csg.js para faces coincidentes. Ex.: esfera de 65 mil triângulos + aba − 2 furos em ~2 s.
- **Primitivas**: tesseladas com `segments` segmentos por volta (esfera: `segments/2` anéis).
- **Extrusão**: tampas trianguladas por *ear clipping* (aceita côncavos); orientação do polígono normalizada para anti-horário.
- **Pós-processamento**:
  1. Triangulação dos polígonos (leque — são convexos).
  2. Solda de vértices (tolerância 1e-5 mm) e indexação.
  3. Remoção de triângulos degenerados (área ≈ 0 ou vértices repetidos).
  4. Posicionamento: menor Z → 0; centro XY no centro da mesa (`--no-center` desativa).
  5. Remoção de pares de triângulos opostos idênticos ("aletas" de espessura zero em tangências).
  6. Cálculo de bounding box, volume (teorema da divergência) e contagem de arestas não-manifold.

## 10. Exportação

### 10.1 3MF (padrão)

Pacote ZIP conforme a especificação 3MF Core:

- `[Content_Types].xml` — tipos `rels` e `model`.
- `_rels/.rels` — relação `http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel` → `/3D/3dmodel.model`.
- `3D/3dmodel.model` — `<model unit="millimeter" xml:lang="en-US">`, metadados `Title`,
  `Application` (`prompt3d`), `Description` (o prompt), um `<object type="model">` com
  `<vertices>`/`<triangles>` (triângulos em ordem anti-horária vista de fora) e um `<build><item/>`.

O Bambu Studio importa o arquivo como projeto/geometria; as configurações de impressão ficam a cargo do usuário.

### 10.2 STL

STL binário (cabeçalho de 80 bytes, contagem, normais calculadas), em milímetros.

## 11. Estrutura do código

```
Cargo.toml
src/
  main.rs            CLI (clap) e despacho de subcomandos
  ui.rs              servidor da interface gráfica e API local
build.rs             ícone/versão no executável do Windows
packaging/windows/   Dockerfile, build.sh, installer.nsi, ícone (make_icon.py), LEIA-ME
  ui/index.html      página da interface (three.js via CDN jsDelivr, versão fixa)
  output.rs          nomes de arquivos de saída
  config.rs          carregamento/mescla da configuração, perfis de impressora
  pipeline.rs        laço de geração/autocorreção
  prompt.rs          prompt de sistema
  scene.rs           tipos da cena, JSON Schema, validação, avaliação → malha
  imaging.rs         silhueta (marching squares) e relevo/litofania a partir de imagens
  import.rs          leitura de STL (binário/ASCII) e 3MF (componentes, transformações, unidades)
  render.rs          rasterizador por software: imagem com 4 vistas do modelo para a IA
  llm/
    mod.rs           trait ModelProvider, tipos comuns, extração de JSON
    anthropic.rs     cliente Messages API (SSE)
    openai.rs        cliente chat/completions
  geometry/
    mod.rs           Vec3, Mat4, Polygon, transformações
    csg.rs           BSP e operações booleanas
    csg_large.rs     booleanas para malhas grandes (fragmentação + raio)
    primitives.rs    box, cylinder, sphere, torus, extrude, revolve
    triangulate.rs   ear clipping
    mesh.rs          malha indexada, solda, volume, checagens, posicionamento
  export/
    mod.rs
    threemf.rs
    stl.rs
```

Dependências: `clap`, `serde`, `serde_json`, `toml`, `reqwest` (blocking, rustls), `zip`, `anyhow`, `dirs`, `tiny_http`, `base64`, `image`, `quick-xml`; build: `embed-resource`.

## 12. Interface gráfica (`prompt3d ui`)

Servidor HTTP local (crate `tiny_http`) que serve uma página única embutida no binário
(`src/ui/index.html`) e abre o navegador. Escolha por interface web local em vez de janela nativa:
renderização 3D de qualidade (three.js/WebGL), sem dependências gráficas pesadas no Rust.

### 12.1 Tela

- **Painel lateral**: abas *Gerar* / *Editar modelo*; campo de descrição (Ctrl/⌘+Enter envia);
  anexar imagens (botão, arrastar e soltar ou colar com Ctrl/⌘+V; miniaturas com remoção);
  com imagem anexada, escolha de **como usar a imagem** (IA interpreta / Silhueta / Relevo-litofania) e seus parâmetros;
  formulário da chave da API quando não há chave configurada;
  seletores rápidos de **modelo Claude** (Sonnet 5.5, Opus 5.5, Haiku 5.5, Fable 5.2; outro modelo definido nas
  configurações aparece como opção extra) e **esforço** (padrão do modelo ou low…max), sincronizados com as configurações;
  configurações recolhíveis (provedor, modelo, endpoint, esforço, tentativas, impressora, resolução —
  lembradas no navegador); **abrir STL / 3MF** (botão, seção "Abrir modelo existente" ou arrastar o arquivo), que
  mostra o modelo e ativa a aba *Editar modelo*; abrir cena `.scene.json` existente; log de atividade em tempo real
  (tentativas, erros de validação, tokens); histórico dos modelos da sessão.
- **Visualizador 3D**: mesa da impressora em escala (grade de 10/50 mm e contorno do volume de impressão),
  modelo com sombreamento por ângulo de vinco (30°) e arestas destacadas. Controles: arrastar = girar,
  rolar = zoom, botão direito = mover; vistas Iso/Frente/Lado/Topo, Enquadrar, Mesa inteira, giro automático,
  arestas e aramado. Ao olhar por baixo, a mesa é ocultada para mostrar a base.
- **Desfazer/refazer alteração** (um nível): depois de uma alteração aplicada, o botão *Desfazer alteração* na barra
  do visualizador (Ctrl/⌘+Z fora de campos de texto e sem marcas na tela) mostra o modelo anterior e vira *Refazer
  alteração* (Ctrl/⌘+Shift+Z). Só a última alteração é guardada; a câmera mantém a vista.
- **Anotação** (botão *Anotar*, com modelo editável): ferramentas Girar, Número (numera peças), Círculo, Seta e
  Caneta; desfazer (Ctrl/⌘+Z) e limpar. Cada marca é presa ao modelo no momento em que é feita: os pontos são
  projetados na superfície (raycast) ou, fora dela, na profundidade da região marcada, e guardados em coordenadas da
  cena (`posição na mesa − offset`); a cada quadro são reprojetados, então acompanham giro, zoom e as vistas. Marcas
  viradas para longe da câmera ficam esmaecidas. Com uma ferramenta de desenho, o botão esquerdo desenha; rolagem e
  botão direito continuam controlando a câmera. As marcas saem com Limpar/Desfazer, ao desligar a anotação ou quando outro modelo é exibido (alteração aplicada, nova geração, item do histórico); depois de uma alteração a câmera mantém a vista.
  Ao aplicar uma alteração com marcas, a vista atual é capturada como JPEG (lado maior até 1568 px) e enviada com
  uma descrição em texto: direção da câmera e, para cada marca, o ponto ou a região da superfície sob ela, em mm no
  sistema da cena e com a face atingida (calculados quando a marca é feita). Traço fechado à mão livre é tratado
  como região. A IA recebe as descrições numeradas pela posição da imagem na mensagem (`prompt::annotation_context`).
- **Painel de informações** (recolhível): nome, descrição, dimensões, volume, triângulos, avisos,
  botões para baixar 3MF / STL / cena e o caminho onde foi salvo.
- Tema claro/escuro conforme o sistema; layout empilhado em telas estreitas.

### 12.2 API local

| Método | Rota | Função |
|--------|------|--------|
| GET | `/` | Página da interface. |
| GET | `/api/config` | Padrões efetivos, impressoras disponíveis, se há chave (nunca a chave). |
| POST | `/api/jobs` | Inicia um job `generate` / `edit` / `render` / `image` (com `images: [{data, note?}]`, em que `note` descreve as marcas de uma vista anotada, até 4000 caracteres; em `image`: `image_mode` = `silhouette`\|`relief` e os parâmetros em `silhouette` / `relief`); retorna `{id}`. |
| POST | `/api/upload` | Corpo binário (STL/3MF, até 256 MB), nome no cabeçalho `X-File-Name` (URL-encoded); grava em `<saída>/importados` e retorna `{source, name}`. Um job `import` (`source`, `source_name`, `instruction` opcional) lê o arquivo e cria a cena inicial; com instrução, já aplica a edição por IA. |
| POST | `/api/key` | Salva (ou remove, se vazia) a chave da API do provedor; retorna o estado mascarado. |
| GET | `/api/jobs/{id}` | Status, log, progresso do streaming e resultado (malha indexada, relatório, URLs dos arquivos e `offset`: posição na mesa = posição na cena + `offset`, em mm). |
| GET | `/files/{nome}` | Download de arquivos do diretório de saída. |

Cada job roda numa thread própria (pilha grande para o CSG). Os arquivos 3MF, STL e a cena são salvos em `--out-dir` (padrão `Documentos/prompt3d`).
Se a porta já estiver em uso por outra instância do prompt3d, o app apenas abre o navegador nela.

### 12.3 Segurança

- Escuta apenas em `127.0.0.1`; o cabeçalho `Host` precisa ser `127.0.0.1:<porta>` ou `localhost:<porta>` (proteção contra DNS rebinding).
- `POST /api/jobs` e `POST /api/upload` exigem o cabeçalho `X-Prompt3d: 1`, o que força preflight CORS: outros sites não conseguem disparar gerações (e custos).
- `sources` de cenas recebidas pela interface só podem ser nomes simples dentro de `<saída>/importados`.
- `/files/` aceita só nomes simples (sem `/`, `\`, `..`), apenas `.3mf`, `.stl` e `.json` do diretório de saída.
- A chave da API permanece no processo do servidor.

## 13. Distribuição para Windows

- **Executável**: `prompt3d.exe` (x86_64-pc-windows-gnu), compilado de forma cruzada num contêiner Docker
  (`packaging/windows/Dockerfile`: Rust 1.86 + MinGW-w64 + NSIS). Ícone e informações de versão embutidos via
  `build.rs` (`embed-resource`, só quando o alvo é Windows).
- **Duplo clique** abre a interface no navegador padrão; a janela de console mostra o log e encerra o app ao ser fechada.
  Em caso de erro ao abrir, o console espera Enter para o usuário conseguir ler a mensagem.
- **Instalador** (`packaging/windows/installer.nsi`, NSIS/Modern UI 2, em português):
  instalação por usuário em `%LOCALAPPDATA%\Programs\prompt3d` (sem UAC/administrador); atalho no Menu Iniciar;
  atalho opcional na Área de Trabalho; exemplos; LEIA-ME; registro em "Aplicativos instalados" com desinstalador.
  A desinstalação mantém os modelos (`Documentos\prompt3d`) e a configuração/chave (`%APPDATA%\prompt3d`).
- **Versão portátil**: `.zip` com o executável, exemplos e LEIA-ME.
- **Build**: `packaging/windows/build.sh` (requer apenas Docker) gera `dist/prompt3d-<versão>-setup.exe` e
  `dist/prompt3d-<versão>-windows-x64.zip`.
- **Assinatura de código**: não incluída; sem ela o Windows SmartScreen exibe um aviso na primeira execução
  ("Mais informações" → "Executar assim mesmo"). Para distribuição pública, assinar com certificado Authenticode.

## 14. Testes

- Unitários: primitivas (volume aproximado vs. fórmula), booleanas (cubo − cilindro), ear clipping,
  validação da cena (ids duplicados, ciclos, dims inválidos), extração de JSON de texto, exportação 3MF (XML bem formado, contagens),
  importação (ida e volta STL/3MF, STL ASCII com normais invertidas, 3MF com componentes em outro arquivo, espelhamento e
  centímetros), booleanas em malhas grandes (esfera de ~40 mil triângulos − cilindro: volume e malha fechada; união e
  interseção), renderização das vistas.
- Integração sem rede: `render` de cenas de exemplo em `examples/`.
- Teste manual: abrir o `.3mf` no Bambu Studio e fatiar.

## 15. Critérios de aceite

1. `prompt3d generate "um cubo de 20 mm com um furo passante de 5 mm"` com `ANTHROPIC_API_KEY` definida
   gera `*.3mf` que abre no Bambu Studio, apoiado na mesa e centralizado, sem erros de malha.
2. Trocar o modelo por `--model claude-opus-5-5`, ou por `--provider openai --model <id> --base-url <url>`, funciona sem recompilar.
3. Uma cena inválida retornada pela IA é corrigida automaticamente (visível com `-v`).
4. `prompt3d render examples/*.json` funciona offline.
5. A chave de API nunca aparece em arquivos ou logs.
6. `prompt3d ui` abre o navegador; gerar um modelo mostra o preview 3D, que pode ser girado com o mouse, e os arquivos podem ser baixados.
7. Anexar um esboço com cotas gera uma peça com essas medidas; anexar só uma foto gera um modelo plausível.
8. No modo Silhueta, um logo com furos gera uma peça fechada com os furos; no modo Litofania, uma foto gera uma placa fechada com espessura proporcional aos tons.
10. Abrir um STL ou 3MF (inclusive projeto do Bambu Studio) mostra o modelo e suas medidas; pedir "faça um furo passante
   de 8 mm no centro" gera um modelo fechado com o furo, salvo como 3MF/STL e com cena que permite continuar editando.
9. No Windows, o instalador roda sem administrador, cria os atalhos, e o app abre com duplo clique e permite informar a chave pela interface.
