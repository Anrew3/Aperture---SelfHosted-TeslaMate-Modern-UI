// Generates src/api/schema.d.ts from the machine contract, docs/openapi.json (which the
// backend generates from its route annotations). `--check` fails if the file is stale.
//
//   pnpm gen:api     # regenerate
//   pnpm check:api   # CI: fail when src/api/schema.d.ts does not match docs/openapi.json
import { readFileSync, writeFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import openapiTS, { astToString } from 'openapi-typescript'

const spec = new URL('../../docs/openapi.json', import.meta.url)
const out = fileURLToPath(new URL('../src/api/schema.d.ts', import.meta.url))

const header =
  '/**\n * GENERATED from docs/openapi.json by `pnpm gen:api` (openapi-typescript). Do not edit.\n' +
  ' * The backend generates docs/openapi.json from its route annotations (utoipa).\n */\n\n'

const ast = await openapiTS(JSON.parse(readFileSync(spec, 'utf8')), {
  // Optional properties stay optional; `null` is spelled out where the backend sends it.
  exportType: false,
  alphabetize: false,
})
const generated = header + astToString(ast)

if (process.argv.includes('--check')) {
  let current = ''
  try {
    current = readFileSync(out, 'utf8')
  } catch {
    /* missing */
  }
  if (current !== generated) {
    console.error('src/api/schema.d.ts is stale: run `pnpm gen:api` (after regenerating docs/openapi.json).')
    process.exit(1)
  }
  console.log('src/api/schema.d.ts matches docs/openapi.json')
} else {
  writeFileSync(out, generated)
  console.log(`wrote ${out}`)
}
