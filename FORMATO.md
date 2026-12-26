# Formato binário da base de CEPs

O executável incorpora um único arquivo `data/cep.bin` por meio de [include_bytes!](crates/cep-core/src/data.rs). O [exportador em Bun](https://github.com/neves/cep/blob/main/src/exportar-rust.ts) o produz a partir da base SQLite consolidada no projeto `cep`.

Cada CEP identifica um município e, quando disponíveis, um logradouro e um bairro. O município fornece nome, UF, código IBGE, DDD e código SIAFI. A seção de detalhes permite recuperar localidade, tipo de logradouro, complemento, categoria e unidade. Latitude e longitude ficam fora do arquivo.

## Convenções

- `u8`, `u32` e `u64` são inteiros sem sinal de 1, 4 e 8 bytes, respectivamente. Inteiros de largura fixa usam **little-endian**. Os campos são contíguos, sem alinhamento.
- `V` representa um inteiro sem sinal em **ULEB128**. Gravar grupos de 7 bits do menos para o mais significativo. Ativar o bit 7 se houver outro byte. Usar a representação mais curta. Em hexadecimal, 0 vira `00`, 127 vira `7f`, 128 vira `80 01` e 1000 vira `e8 07`.
- `texto` contém o comprimento em bytes como `V`, seguido dos bytes UTF-8, sem terminador. Comparar textos lexicograficamente pelos bytes, sem normalizar acentos ou caixa.
- As posições do cabeçalho são absolutas em bytes. Os índices de blocos usam posições relativas à sua seção comprimida. O intervalo `[início, fim)` exclui o fim. Os índices apontam para os **bytes comprimidos**.
- O gerador usa Zstandard nível 19, sem dicionário externo. Cada bloco comprimido é um quadro independente. O leitor pode descomprimir apenas o intervalo selecionado. Para reproduzir os bytes exatos, usar a mesma implementação e configuração do gerador.
- Os IDs começam em 1 e correspondem à posição na ordem de cada dicionário. Podem mudar entre versões.

## Cabeçalho CEPB v5

Os primeiros 68 bytes descrevem o arquivo completo. Os nomes das seções abaixo são rótulos para a documentação. Nenhuma delas precisa ser extraída para disco.

| Byte | Tipo | Conteúdo |
|---:|---|---|
| 0 | 4 bytes | Assinatura ASCII `CEPB` |
| 4 | u32 | Versão 5 |
| 8 | u32 | Quantidade de CEPs |
| 12 | u32 | Modificação do SQLite de origem em segundos Unix |
| 16 | u32 | Início de `bitmap.zst`, sempre 68 |
| 20 | u32 | Início de `cities.zst` |
| 24 | u32 | Início de `names.idx` |
| 28 | u32 | Início de `names.zst` |
| 32 | u32 | Início de `rows.idx` |
| 36 | u32 | Início de `rows.zst` |
| 40 | u32 | Início de `catalogs` |
| 44 | u32 | Início de `complements.idx` |
| 48 | u32 | Início de `complements.zst` |
| 52 | u32 | Início de `details.idx` |
| 56 | u32 | Início de `details.zst` |
| 60 | u32 | Tamanho total em bytes |
| 64 | u32 | CRC-32/ISO-HDLC de todo o arquivo, com os quatro bytes deste campo zerados |

Cada seção termina no início da seguinte. A última termina no tamanho total indicado. A compilação verifica assinatura, versão, limites e CRC. A data embutida alimenta `DB_UPDATED_AT` mesmo quando o arquivo é copiado.

## Geração e ordenação

A chave primária inteira no SQLite garante unicidade. O gerador ordena os registros pelo valor numérico do CEP. Para exibição, completar com zeros à esquerda até oito dígitos. Logradouros e bairros nulos ou vazios recebem ID 0. Os demais valores são deduplicados separadamente em cada dicionário.

### Municípios em `cities.zst`

Um único quadro Zstd contém os seguintes campos após a descompressão.

```text
V       quantidade de municípios
repetir para cada município
  texto nome
  texto UF
  V     código IBGE
  u8    DDD
  V     código SIAFI + 1, ou 0 quando ausente
```

A v4 acrescenta o SIAFI após o DDD. Valores de 0 a 9.999 são codificados de 1 a 10.000. A versão da base e a do leitor devem coincidir.

Ordenar as tuplas distintas por nome, UF, código IBGE e DDD, nessa ordem. O ID do município é obrigatório e não equivale ao código IBGE.

### Nomes em `names.idx` e `names.zst`

Os logradouros vêm antes dos bairros. Cada conjunto tem sua própria numeração e ordenação. Dividir cada sequência ordenada em blocos de até 8.192 nomes, preenchendo todos os blocos exceto, possivelmente, o último.

| Posição em `names.idx` | Tipo | Conteúdo |
|---:|---|---|
| 0 | u32 | Quantidade de logradouros |
| 4 | u32 | Quantidade de bairros |
| 8 | u32 | Número de blocos de logradouros L |
| 12 | u32 | Número de blocos de bairros B |
| 16 | u32[L + 1] | Posições dos logradouros em `names.zst` |
| 16 + 4 × (L + 1) | u32[B + 1] | Posições dos bairros em `names.zst` |

Cada vetor inclui a posição final. O último valor do primeiro vetor se repete no início do segundo. O primeiro valor global é zero e o último é o tamanho de `names.zst`.

Cada bloco de `names.zst` usa **front coding**. Começar com uma sequência de bytes vazia como nome anterior. Após descomprimir o quadro, ler os campos abaixo.

```text
V       quantidade de nomes no bloco
repetir para cada nome
  V     comprimento P do maior prefixo comum com o anterior
repetir para cada nome, na mesma ordem
  u8[]  bytes do sufixo seguidos por um byte zero
```

Ler todos os comprimentos antes dos sufixos. O terminador NUL é obrigatório mesmo para sufixos vazios. O exportador rejeita NUL nos nomes de logradouros, bairros e complementos. Concatenar os primeiros P bytes do nome anterior com o sufixo e guardar o resultado como novo anterior. O primeiro P é zero. Por exemplo, após `Rua das Flores`, gravar `Rua das Palmeiras` como P = 8 e o sufixo `Palmeiras` seguido por zero. O corte pode ocorrer dentro de um caractere multibyte. Decodificar UTF-8 apenas após reconstruir o nome inteiro.

Para um ID positivo, usar o vetor do respectivo dicionário. O bloco é `floor((id - 1) / 8192)` e a posição local é `(id - 1) % 8192`. Reconstruir desde o primeiro nome do bloco até a posição desejada.

### Registros em `rows.idx` e `rows.zst`

Os três primeiros dígitos do CEP selecionam uma das 1.000 faixas. A faixa de índice `b` começa em `b × 100000` e termina antes de `(b + 1) × 100000`. A quantidade de registros por faixa varia.

A seção `rows.idx` reúne três vetores de u32 contíguos. Os primeiros 1.001 valores delimitam os quadros de `rows.zst`. Os limites inicial e final são zero e o tamanho da seção comprimida. Limites consecutivos iguais indicam faixa vazia. A partir do byte 4.004, há 1.000 contagens de CEPs anteriores a cada faixa. A partir do byte 8.004, há uma contagem dos bits ativos anteriores a cada bloco de 128 bytes de L2, incluindo o último bloco parcial.

Cada faixa não vazia contém um quadro Zstd com os seguintes campos.

```text
V quantidade de grupos
repetir por grupo
  V ID do município
  V quantidade de registros
V N registros na faixa, igual à soma das quantidades dos grupos
V S mudanças de logradouro
V H mudanças de bairro
u8[ceil(N/8)] máscara de logradouros
u8[ceil(N/8)] máscara de bairros
u8[S] bytes baixos dos IDs de logradouro
u8[S] bytes intermediários dos IDs de logradouro
u8[S] bytes altos dos IDs de logradouro
u8[H] bytes baixos dos IDs de bairro
u8[H] bytes altos dos IDs de bairro
```

Um grupo reúne CEPs consecutivos de um município na ordem de leitura. As duas máscaras começam com ID anterior zero a cada faixa e continuam entre grupos. O bit i, do menos ao mais significativo, indica que o ID mudou no registro i, inclusive quando voltou a zero. Os bits de preenchimento são zero. Contar os bits ativos da máscara até i inclusive. Para contagem zero, usar ID zero. Para contagem k positiva, combinar os bytes de índice k − 1 em cada vetor da coluna, do menos ao mais significativo. Os limites de ID são 16.777.215 para logradouros e 65.535 para bairros.

Os números dos CEPs estão apenas no bitmap. Para uma consulta individual, localizar o bit de L2 conforme a seção abaixo. Somar a contagem anterior ao bloco de 128 bytes ao número de bits ativos dentro desse bloco antes do CEP. Subtrair a contagem anterior à faixa para obter a posição i, começando em zero. O primeiro grupo cuja quantidade acumulada ultrapassa i fornece o município.

Para percorrer uma faixa, começar no grupo de 512 números que contém seu limite inferior. Usar as contagens de L0 e L1 para localizar as palavras e folhas correspondentes. Enumerar os bits ativos em ordem, descartando os números anteriores ao início da faixa, e consumir N CEPs.

### Campos adicionais preservados desde a v2

Os cinco campos adicionais distinguem texto vazio de valor nulo.

`catalogs` contém dois dicionários sem compressão, primeiro de tipos de logradouro e depois de categorias. Cada um começa com a quantidade V, seguida dos textos distintos não nulos em ordem binária UTF-8. O ID 0 indica nulo.

`complements.idx` contém a quantidade de complementos, a quantidade B de blocos e B + 1 posições relativas a `complements.zst`, todos u32. Cada bloco contém até 256 entradas e usa a mesma codificação de prefixos de `names.zst`. Dividir o ID menos um por 256 para localizar o bloco e usar o resto como posição.

`details.idx` contém 1.001 posições u32 relativas a `details.zst`, com as mesmas faixas de `rows.idx`. Posições consecutivas iguais indicam ausência de detalhes. Cada quadro Zstd contém registros esparsos até o fim do quadro, sem contagem inicial. O acumulador começa em zero. Somar o delta V para obter a **posição do registro dentro da faixa**, contando desde zero e incluindo todos os municípios, mesmo os filtrados. Só o primeiro delta pode ser zero.

Após o delta, ler uma máscara u8 de 1 a 31. Consumir apenas os campos ativos na ordem abaixo.

| Bit | Campo | Codificação | Valor quando ausente |
|---:|---|---|---|
| 0 | tipoLogradouro | V, ID no catálogo de tipos | Primeira palavra do logradouro até o primeiro espaço ASCII, se constar no catálogo, ou nulo |
| 1 | categoria | V, ID no catálogo de categorias | `logradouro` se o ID do logradouro for positivo, ou nulo |
| 2 | localidade | texto | nulo |
| 3 | unidade | texto | nulo |
| 4 | complemento | V, ID positivo no dicionário de complementos | nulo |

Um registro sem entrada esparsa usa todos os valores padrão. Uma exceção com ID zero anula o valor inferido. A consulta de existência e a leitura dos três IDs originais dispensam as seções adicionais.

## Índice de existência em `bitmap.zst`

Um único quadro Zstd com tamanho descomprimido declarado contém o bitmap de todas as faixas. O primeiro acesso descomprime o quadro em uma alocação compartilhada pelo processo via `LazyLock`. A consulta de existência dispensa os blocos de registros. As posições internas abaixo referem-se aos bytes descomprimidos.

O cabeçalho tem cinco contagens `u32` nesta ordem — `nL0, nL1, nR0, nR1, nL2`. Após os 20 bytes do cabeçalho, os vetores aparecem **na ordem da tabela**.

| Vetor | Tipo | Função |
|---|---|---|
| R0 | u32[nR0] | Contagens acumuladas de bits ativos em L0 |
| R1 | u32[nR1] | Contagens acumuladas de bits ativos em L1 |
| L0 | u64[nL0] | Um bit por grupo de 512 números possíveis |
| L1 | u64[nL1] | Uma palavra por grupo presente em L0, um bit por grupo de 8 números |
| L2 | u8[nL2] | Um byte por grupo presente em L1, um bit por CEP |

Numerar bits a partir do menos significativo. L0 tem 3.052 palavras para cobrir 100 milhões de números. Zerar os bits excedentes. Emitir L1 e L2 na ordem crescente dos bits ativos do nível anterior, omitindo grupos vazios. Portanto, nL1 é a soma de bits ativos de L0 e nL2 é a soma de bits ativos de L1.

Para cada nível de palavras L, gravar `ceil(nL / 16)` contagens. R[k] é o total de bits ativos nas palavras de índice menor que `16 × k`. Para calcular `rank(L, i)`, contar os bits ativos **anteriores** ao bit global i. Começar em R[floor(i / 1024)], somar os bits ativos das palavras completas desde esse ponto e os bits anteriores a i na palavra final. O leitor usa a operação de contagem de bits POPCNT.

```text
i = floor(cep / 512)
se o bit i de L0 estiver desligado, retornar falso
j = 64 × rank(L0, i) + (floor(cep / 8) mod 64)
se o bit j de L1 estiver desligado, retornar falso
k = rank(L1, j)
retornar se o bit (cep mod 8) de L2[k] está ligado
```

## Consulta e validação

O [leitor](crates/cep-core/src/lookup.rs) descarta CEPs ausentes pelo bitmap e reutiliza a última faixa descomprimida. A consulta direta usa a posição calculada pelo bitmap e as [máscaras de mudanças](crates/cep-core/src/rows.rs). A busca e a consulta por prefixo reutilizam os nomes de logradouro e bairro consecutivos dentro de cada lista.

Ao implementar outro leitor, verificar limites, índices não decrescentes, posições finais, IDs, comprimentos de prefixos, ordem estrita dos CEPs e consumo integral de cada bloco. A [verificação da base](README.md#verificação-da-base) confere as contagens do bitmap e a presença de cada CEP.

## Referência de tamanho

Para os mesmos 1.623.192 CEPs, a v1 ocupa 9.680.925 bytes e a v2 ocupa 10.409.841 bytes (+728.916 bytes, 7,53%). As seis seções anteriores são idênticas. Há 54.470 complementos distintos distribuídos em 213 blocos.

A v4 ocupa 9.418.273 bytes para os mesmos CEPs, um acréscimo de 12.603 bytes sobre a v3. Apenas o dicionário de municípios mudou de conteúdo.

## Benchmark histórico da v3

A v3 ocupa 9.405.670 bytes, 1.004.171 a menos que a v2 e 275.255 a menos que a v1. Os quadros de registros passaram de 4.844.527 para 3.812.108 bytes. Os novos índices acrescentaram 28.248 bytes. O executável release com HTTP passou de 11.092.576 para 10.095.584 bytes.

O [comparativo HTTP](scripts/bench_queries.ts) inicia um servidor local por vez, com quatro workers. Para repetir, preserve uma cópia do executável release da revisão ecd38b4, compile a v3 com `mise exec -- cargo build --locked --release` e execute `mise exec -- bun scripts/bench_queries.ts /caminho/cep-v2 target/release/cep`.

Ordem das execuções na máquina local — v2, v3, v3, v2. Cada rota recebe uma consulta de aquecimento e o script exige status 200 e corpo idêntico em todas as respostas. Por execução são 80 consultas sequenciais a oito prefixos com limite 10, 20 buscas sequenciais por cinco termos com limite 5 e 4.096 consultas individuais distribuídas entre quatro clientes. As duas colunas de cada versão mostram p50 e p95 em milissegundos por rodada.

| Cenário | v2 rodada 1 | v2 rodada 2 | v3 rodada 1 | v3 rodada 2 |
|---|---:|---:|---:|---:|
| Prefixos | 32,544 / 38,168 | 28,770 / 39,806 | 13,994 / 24,164 | 14,494 / 24,607 |
| Busca textual | 536,789 / 549,679 | 540,365 / 560,487 | 531,995 / 554,007 | 526,675 / 541,749 |
| HTTP concorrente | 8,322 / 15,944 | 7,958 / 16,304 | 7,859 / 15,080 | 7,373 / 15,439 |

A vazão concorrente foi de 475,6 e 482,6 requisições/s na v2 e 508,2 e 488,4 na v3. A melhora mais consistente ocorreu nos prefixos, que também se beneficiam da reutilização dos nomes. A variação entre rodadas e a amostra pequena de termos limitam conclusões sobre busca e concorrência.

## Benchmark histórico da transição para v2

O [exemplo de medição](examples/bench_lookup.rs) usa a mesma amostra determinística de 4.000 CEPs existentes em ambas as versões. Cada etapa aquece com 100 consultas e mede três passagens completas. A etapa de IDs usa `lookup_row`. A etapa JSON mede `format_lookup_json` de ponta a ponta dentro da biblioteca, incluindo a consulta dos IDs, a resolução dos nomes e a formatação, sem rede ou escrita no terminal. Os tempos são por consulta. O pico de memória residente (VmHWM) é do processo inteiro.

Para reproduzir, execute `mise exec -- cargo run --locked --release --example bench_lookup` na raiz do projeto. Para a v1, use o mesmo arquivo de exemplo sobre a revisão `8e683f8`, com os dados daquela revisão. As medições locais usaram Rust 1.99.1, uma tarefa por vez e o perfil release do projeto.

| Versão e execução | IDs p50 (µs) | IDs p95 (µs) | JSON p50 (ms) | JSON p95 (ms) | Pico (KiB) |
|---|---:|---:|---:|---:|---:|
| v1 inicial | 228,6 | 861,0 | 3,676 | 5,330 | 13.588 |
| v1 repetição | 228,4 | 866,7 | 3,318 | 4,413 | 13.364 |
| v1 controle final | 261,4 | 1.146,2 | 3,447 | 5,347 | 13.276 |
| v2 final, primeira execução | 233,2 | 892,1 | 3,391 | 4,946 | 14.228 |
| v2 final, segunda execução | 235,0 | 912,8 | 3,394 | 4,626 | 14.168 |

As duas execuções da v2 final ocorreram antes e depois do controle final da v1. As latências da v2 ficaram dentro da variação observada na v1. O executável com HTTP passou de 10.359.352 para 11.092.576 bytes, incluindo o arquivo embutido. Os valores variam com a máquina, a carga, a base e o compilador.

## Comparação da v4 com a v5

Na base de 1.623.192 CEPs, o arquivo passou de 9.418.273 para 8.260.441 bytes. O bitmap passou de 1.210.137 para 504.192 bytes no arquivo. O processo mantém 1.210.137 bytes descomprimidos após o primeiro uso. O executável release com HTTP passou de 10.109.456 para 8.954.056 bytes. A comparação independente dos dicionários verificou os mesmos 694.908 logradouros, 43.729 bairros e 54.470 complementos por ID.

Os resultados abaixo são médias das medianas e dos p95 de duas rodadas locais em ordem v4, v5, v5, v4. Para a primeira verificação de existência, foram 30 processos novos por versão, alternados. O tempo inclui a inicialização do bitmap e exclui a criação do processo.

| Consulta | v4 p50 | v5 p50 | v4 p95 | v5 p95 |
|---|---:|---:|---:|---:|
| Primeira existência (ms) | 0,015 | 7,858 | 0,019 | 8,992 |
| Existência após inicialização (ns) | 447 | 474 | 897 | 929 |
| IDs do registro (µs) | 89,07 | 88,66 | 330,63 | 325,99 |
| JSON na biblioteca (ms) | 3,143 | 1,707 | 4,060 | 2,258 |
| Prefixo HTTP (ms) | 14,38 | 8,12 | 24,99 | 12,15 |
| CEP HTTP com quatro clientes (ms) | 7,90 | 4,15 | 15,67 | 8,22 |
| Busca textual HTTP isolada (ms) | 534,39 | 527,37 | 551,57 | 542,28 |

A vazão média com quatro clientes passou de 494,9 para 919,2 requisições/s. A busca textual no comparativo geral teve medianas de 533,6 e 888,7 ms na v4 e 526,2 e 531,5 ms na v5. A tabela usa a repetição apenas da busca em ordem inversa devido à dispersão da v4. A diferença na busca isolada é pequena. O pico residente médio do processo de teste foi de 13.306 KiB na v4 e 12.940 KiB na v5. Essa medida inclui páginas do executável.

Para reproduzir, compile o mesmo [exemplo](examples/bench_lookup.rs) nas duas árvores, usando a revisão 5679f45 como base da v4 e copiando o exemplo atualizado para ela. Use `mise exec -- cargo build --release --locked --bin cep --example bench_lookup`. Execute `target/release/examples/bench_lookup --cold-only` para a primeira existência e remova a opção para medir 12.000 consultas por etapa sobre a mesma amostra de 4.000 CEPs. Para HTTP, execute `mise exec -- bun scripts/bench_queries.ts /caminho/cep-v4 target/release/cep`. O script compara os corpos das respostas e mede por rodada 80 prefixos, 20 buscas e 4.096 consultas concorrentes. Para isolar a busca, selecione apenas o caso `search` no script e inverta os caminhos.
