// 检查前端构建产物的 gzip 体积是否在预算内，防止依赖膨胀悄悄进入发布包。
// 由 `pnpm build` 生成 ../static/ant 后运行：node scripts/check-bundle.mjs
import { readdirSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { gzipSync } from 'node:zlib';

const KB = 1024;
const here = dirname(fileURLToPath(import.meta.url));
const outDir = join(here, '..', '..', 'static', 'ant');

// 预算（gzip 后）：入口业务代码、全部 JS 合计、CSS 合计。
const BUDGETS = [
  { label: '入口 app.*.js', match: /^app\..*\.js$/, limit: 250 * KB },
  { label: '全部 JS 合计', match: /\.js$/, limit: 500 * KB },
  { label: '全部 CSS 合计', match: /\.css$/, limit: 60 * KB },
];

let files;
try {
  files = readdirSync(outDir);
} catch {
  console.error(`找不到产物目录 ${outDir}，请先执行 pnpm build`);
  process.exit(1);
}

const sizes = files.map((name) => {
  const raw = readFileSync(join(outDir, name));
  return { name, raw: raw.length, gzip: gzipSync(raw, { level: 9 }).length };
});

const rows = [...sizes].sort((a, b) => b.gzip - a.gzip);
console.log('产物体积（gzip）：');
for (const row of rows) {
  console.log(`  ${row.name.padEnd(36)} ${(row.gzip / KB).toFixed(2).padStart(8)} KB`);
}

let failed = false;
for (const budget of BUDGETS) {
  const matched = sizes.filter((item) => budget.match.test(item.name));
  if (!matched.length) {
    console.error(`✗ ${budget.label}：未找到匹配产物`);
    failed = true;
    continue;
  }
  const total = matched.reduce((sum, item) => sum + item.gzip, 0);
  const ok = total <= budget.limit;
  if (!ok) failed = true;
  console.log(`${ok ? '✓' : '✗'} ${budget.label}：${(total / KB).toFixed(2)} KB / 预算 ${(budget.limit / KB).toFixed(0)} KB`);
}

if (failed) {
  console.error('前端体积超出预算，请检查新增依赖或拆分方案。');
  process.exit(1);
}
