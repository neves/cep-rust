# `cep` — consulta, busca e servidor REST de CEPs em Rust

Workspace Rust (`edition = 2021`, dependência única de runtime: `zstd`) com base compacta embutida no binário:

- **`crates/cep-core`** — consulta por CEP e prefixo, estatísticas, filtros, formatação e busca textual. O [formato binário](FORMATO.md) descreve o arquivo único `data/cep.bin`, os índices e a codificação dos registros.
- **`crates/cep-http`**: servidor HTTP/1.1 sem frameworks, pool fixo de workers com fila limitada (`sync_channel`), keep-alive, timeouts, shutdown gracioso, `ETag`/`304`, CORS opcional, `X-Content-Type-Options: nosniff`, métricas Prometheus e OpenAPI.
- **Crate raiz `cep`**: CLI unificado com servidor HTTP habilitado pela feature `http` (padrão).

## Campos e compatibilidade

O CEPB v5 exige atualizar juntos o leitor e a base. O primeiro acesso ao bitmap inicializa uma cópia compartilhada por todo o processo. Para acessar os bytes diretamente em Rust, use `let bytes: &[u8] = &cep_core::BITMAP;`. A CLI e a API HTTP retornam `cep`, `municipio`, `uf`, `codigoIbge`, `ddd`, `logradouro`, `bairro`, `localidade`, `tipoLogradouro`, `complemento`, `categoria`, `unidade` e `siafi`. CSV e TSV seguem essa ordem e têm 13 colunas. O código municipal `siafi` é um inteiro sem preenchimento à esquerda, também disponível em `cidades` e em `stats.cepsByCity`. Campos ausentes aparecem como `null` no JSON e vazios nos formatos tabulares. As coordenadas ficam de fora.

## Uso via CLI

```sh
# Consulta simples e múltipla
cep 01001001
cep --pretty 01001001 87010-000
cep --tsv 01001001
cep --csv 01001001

# Verificação de existência (exit 0 se todos válidos, 1 caso contrário)
cep --exists 01001001

# Consulta por prefixo
cep --prefix 87010 --limit 20

# Entrada via stdin
cat ceps.txt | cep
cep - < ceps.txt

# Estatísticas e cidades
cep stats
cep cidades --uf PR --ddd 44 --q Maringa
cep cidades --ibge 4115200

# Busca textual com filtros (ativada por padrão)
cep search "Avenida Paulista" --uf SP --limit 10
cep search --uf PR --ddd 44 --cidade Maringa --tsv --limit 20
```

Para compilar apenas o CLI sem servidor HTTP:

```sh
cargo build --release --no-default-features
```

## Servidor REST

```sh
cep --serve --host 127.0.0.1 --port 8080 --workers 4 --cors
```

Endpoints principais:

- `GET /` — página HTML (quando `Accept: text/html`) ou metadados JSON.
- `GET /health` — status do serviço.
- `GET /metrics` — métricas no formato Prometheus (`requests`, `hits`, `misses`, `errors`, `duration_seconds`).
- `GET /cep/{cep}` e `GET /exists/{cep}` — consulta individual ou verificação de existência.
- `GET|POST /cep` e `GET|POST /exists` — consulta em lote (`?ceps=...` ou corpo texto/JSON).
- `GET /cep?prefix={p}&limit={n}` — consulta por prefixo (limite 1–1000).
- `GET /stats`, `GET /cidades` (filtros `uf`, `ddd`, `q`) e `GET /cidades/{ibge}`.
- `GET /search` — busca textual com filtros `q`, `uf`, `ddd`, `cidade`, `ibge` e `limit` (1–200).
- `GET /openapi.json` (ou `/swagger.json`) — especificação OpenAPI.

## Verificação do projeto

Na raiz do repositório, instale as ferramentas com o mise e rode a verificação local.

```sh
mise install
mise exec -- rustup component add clippy rustfmt llvm-tools-preview
mise run check
```

| Comando | O que verifica |
| --- | --- |
| `mise run check` | Executa localmente as etapas afetadas pelas mudanças |
| `mise run check-full` | Executa todas as etapas obrigatórias e atualiza o cache local |
| `mise run check-fast` | Formatação, compilação de todos os alvos, Clippy sem avisos, ShellCheck e actionlint |
| `mise run test` | Testes do workspace, inclusive exemplos da documentação, e testes do CLI sem HTTP |
| `mise run check-data` | Integridade dos blocos, índices, registros e bitmap |
| `mise run check-security` | Vulnerabilidades, dependências sem uso, versões duplicadas, origens e licenças de terceiros |
| `mise run coverage` | 100% das linhas, funções e regiões do código-fonte do workspace com as features padrão |
| `mise run check-perf` | Tamanho do binário de release, tempo e memória do CLI, vazão e latência HTTP |

Na primeira execução, `check` roda todas as etapas. Nas seguintes, compara o conteúdo dos arquivos, inclusive os novos visíveis ao Git, as versões das ferramentas e a configuração de compilação com os resultados em `target/check-cache/`. O cache de segurança expira após 24 horas. Falhas ou mudanças durante a execução impedem a gravação dos novos resultados.

Uma alteração apenas em arquivos Markdown refaz a documentação. Mudanças no servidor HTTP repetem a cobertura do workspace e preservam os testes do CLI sem HTTP. Mudanças em `cep-core`, na base ou no arquivo de dependências invalidam ambos. A cobertura já executa os testes padrão, por isso o comando global só executa separadamente os testes sem HTTP e os da documentação.

Para investigar falhas intermitentes ou alterações externas ao repositório, use `mise run check-full`. O comando ignora os resultados anteriores e mantém o cache de compilação do Cargo. Com a variável `CI` definida, `check` também executa tudo sem reutilizar ou gravar resultados locais.

O GitHub Actions executa `mise run check-full` em Linux e macOS a cada push, pull request e grupo da fila de merge. O comando reúne as verificações acima, exceto os benchmarks, e exige que a documentação compile sem avisos. Compilação, Clippy, testes e documentação cobrem tanto o workspace padrão quanto o CLI sem HTTP. A auditoria também roda semanalmente.

A política em `deny.toml` se aplica às dependências externas. Para verificar licenças, o script trata apenas os membros do workspace como privados numa cópia temporária dos metadados do Cargo. Os manifestos permanecem inalterados.

### Verificação da base

A verificação percorre todos os CEPs, confere a ordem, os índices e as referências aos dicionários. Verifica também se o bitmap contém cada CEP, se as contagens acumuladas estão corretas e se o total de bits corresponde ao total de registros. Execute `mise run check-data`.

### Benchmarks

`mise run check-perf` compila a versão de release e compara os resultados do CLI com o histórico sem gravar uma nova medição. A medição de memória usa `/usr/bin/time` (GNU time no Linux). Para registrar uma medição e gerar o relatório, use os comandos abaixo.

```sh
bun scripts/bench_history.ts --build
mise run bench-report
```

## Atualização da base

O [projeto cep](https://github.com/neves/cep) gera o arquivo `cep.bin` a partir da versão validada de `dados/cep.sqlite`. Na raiz daquele projeto, execute `mise exec -- bun run exportar rust`. Com os repositórios lado a lado, importe o pacote pronto na raiz de `cep-rust` com o comando abaixo.

```sh
mise exec -- ./update.sh ../cep/.tmp/exportacao/cep.bin
```

O script copia o arquivo, testa a integridade e recompila o executável. Em caso de falha, restaura a versão anterior de `data/cep.bin`. Execute `mise run test` para conferir também os exemplos de consulta e os totais de referência da versão.
