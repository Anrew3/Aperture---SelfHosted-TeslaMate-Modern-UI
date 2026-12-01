// Vitest setup: load the small hand-made sample dataset (src/mocks/datasets/sample) before any test
// module imports the mocks, so their tables are built from it.
import { initData } from './data'

await initData('sample')
