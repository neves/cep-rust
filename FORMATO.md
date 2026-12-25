# Formato binário da base de CEPs

O executável incorpora um único arquivo `data/cep.bin` por meio de [include_bytes!](crates/cep-core/src/data.rs). O [exportador em Bun](https://github.com/neves/cep/blob/main/src/exportar-rust.ts) o produz a partir da base SQLite consolidada no projeto `cep`.

Cada CEP identifica um município e, quando disponíveis, um logradouro e um bairro. O município fornece nome, UF, código IBGE e DDD. Não há campos separados para tipo de logradouro, localidade, complemento, categoria, coordenadas ou unidade.

## Convenções

- `u8`, `u32` e `u64` são inteiros sem sinal de 1, 4 e 8 bytes, respectivamente. Inteiros de largura fixa usam **little-endian**. Os campos são contíguos, sem alinhamento.
- `V` representa um inteiro sem sinal em **ULEB128**. Gravar grupos de 7 bits do menos para o mais significativo. Ativar o bit 7 se houver outro byte. Usar a representação mais curta. Em hexadecimal, 0 vira `00`, 127 vira `7f`, 128 vira `80 01` e 1000 vira `e8 07`.
- `texto` contém o comprimento em bytes como `V`, seguido dos bytes UTF-8, sem terminador. Comparar textos lexicograficamente pelos bytes, sem normalizar acentos ou caixa.
- As posições do cabeçalho são absolutas em bytes. Os índices de blocos usam posições relativas à sua seção comprimida. O intervalo `[início, fim)` exclui o fim. Os índices apontam para os **bytes comprimidos**.
- O gerador usa Zstandard nível 19, sem dicionário externo. Cada bloco comprimido é um quadro independente. O leitor pode descomprimir apenas o intervalo selecionado. Para reproduzir os bytes exatos, usar a mesma implementação e configuração do gerador.
- Os IDs começam em 1 e correspondem à posição na ordem de cada dicionário. Podem mudar entre versões.

## Cabeçalho CEPB v1

Os primeiros 48 bytes descrevem o arquivo completo. Os nomes das seções abaixo são rótulos para a documentação. Nenhuma delas precisa ser extraída para disco.

| Byte | Tipo | Conteúdo |
|---:|---|---|
| 0 | 4 bytes | Assinatura ASCII `CEPB` |
| 4 | u32 | Versão 1 |
| 8 | u32 | Quantidade de CEPs |
| 12 | u32 | Modificação do SQLite de origem em segundos Unix |
| 16 | u32 | Início de `bitmap.bin`, sempre 48 |
| 20 | u32 | Início de `cities.zst` |
| 24 | u32 | Início de `names.idx` |
| 28 | u32 | Início de `names.zst` |
| 32 | u32 | Início de `rows.idx` |
| 36 | u32 | Início de `rows.zst` |
| 40 | u32 | Tamanho total em bytes |
| 44 | u32 | CRC-32/ISO-HDLC de todo o arquivo, com os quatro bytes deste campo zerados |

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
```

Ordenar as tuplas distintas por nome, UF, código IBGE e DDD, nessa ordem. O ID do município é obrigatório e não equivale ao código IBGE.

### Nomes em `names.idx` e `names.zst`

Os logradouros vêm antes dos bairros. Cada conjunto tem sua própria numeração e ordenação. Dividir cada sequência ordenada em blocos de até 16.384 nomes, preenchendo todos os blocos exceto, possivelmente, o último.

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
  V     comprimento S do sufixo
  u8[S] sufixo
```

Concatenar os primeiros P bytes do nome anterior com o sufixo e guardar o resultado como novo anterior. O primeiro P é zero. Por exemplo, após `Rua das Flores`, gravar `Rua das Palmeiras` como P = 8, S = 9 e `Palmeiras`. O corte pode ocorrer dentro de um caractere multibyte. Decodificar UTF-8 apenas após reconstruir o nome inteiro.

Para um ID positivo, usar o vetor do respectivo dicionário. O bloco é `floor((id - 1) / 16384)` e a posição local é `(id - 1) % 16384`. Reconstruir desde o primeiro nome do bloco até a posição desejada.

### Registros em `rows.idx` e `rows.zst`

Os três primeiros dígitos do CEP selecionam uma das 1.000 faixas. A faixa de índice `b` começa em `b × 100000` e termina antes de `(b + 1) × 100000`. A quantidade de registros por faixa varia.

`rows.idx` contém exatamente 1.001 valores `u32`, sem cabeçalho. O primeiro é zero e o último é o tamanho de `rows.zst`. Para a faixa b, ler o intervalo `[índice[b], índice[b + 1])`. Posições iguais indicam faixa vazia, sem quadro Zstd. Cada faixa não vazia contém um quadro com a estrutura abaixo.

```text
V quantidade de grupos
repetir para cada grupo
  V ID do município
  V quantidade de registros
  repetir para cada registro
    V delta do CEP
    V ID do logradouro ou 0
    V ID do bairro ou 0
```

Um grupo reúne a sequência máxima de registros consecutivos do mesmo município na ordem dos CEPs. Um município pode reaparecer em outro grupo. Iniciar o acumulador em `b × 100000`. Somar cada delta **sem reiniciar na mudança de município**. Apenas o primeiro delta da faixa pode ser zero. Mesmo ao filtrar por município, consumir os deltas dos grupos ignorados.

Exemplo sintético para a faixa 010, com IDs fictícios. Os bytes em hexadecimal representam o conteúdo antes da compressão.

```text
02             dois grupos
01 02          município 1, dois registros
e8 07 05 03    +1000 → 01001000, logradouro 5, bairro 3
01 06 03       +1    → 01001001, logradouro 6, bairro 3
02 01          município 2, um registro
09 00 00       +9    → 01001010, sem logradouro nem bairro
```

## Índice de existência em `bitmap.bin`

Esta seção sem compressão é derivado dos CEPs em `rows.zst`. Permite verificar a existência exata sem descomprimir registros.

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

A consulta individual pode descartar um CEP ausente pelo [bitmap](crates/cep-core/src/bitmap.rs). Para obter o endereço, o [leitor](crates/cep-core/src/lookup.rs) calcula a faixa por divisão inteira, reutiliza a última faixa descomprimida quando disponível e [percorre os registros](crates/cep-core/src/rows.rs) até alcançar ou ultrapassar o CEP. Resolve o município pelo ID e reconstrói os nomes solicitados. O acesso à faixa é direto, mas a leitura dentro dela é sequencial.

Ao implementar outro leitor, verificar limites, índices não decrescentes, posições finais, IDs, comprimentos de prefixos, ordem estrita dos CEPs e consumo integral de cada bloco. A [verificação da base](README.md#verificação-da-base) confere as contagens do bitmap e a presença de cada CEP.

## Referência de tamanho

A primeira exportação CEPB v1 contém 1.623.192 CEPs e ocupa 9.680.925 bytes, incluindo o cabeçalho de 48 bytes. São 5.571 entradas municipais, 694.908 logradouros e 43.729 bairros. Das 1.000 faixas, 878 têm registros.
