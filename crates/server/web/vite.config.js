import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

export default defineConfig({
  plugins: [react()],
  base: '/ant/',
  build: {
    outDir: '../static/ant',
    emptyOutDir: true,
    assetsDir: '.',
    cssCodeSplit: false,
    // antd 单独成 vendor chunk 体积较大但长期缓存命中，预算由 scripts/check-bundle.mjs 把关。
    chunkSizeWarningLimit: 900,
    rollupOptions: {
      output: {
        // 文件名带内容哈希，配合服务端 immutable 长缓存；入口仍以 app.* 命名便于排查。
        entryFileNames: 'app.[hash].js',
        chunkFileNames: 'chunk-[name].[hash].js',
        assetFileNames: (asset) => (asset.name?.endsWith('.css') ? 'app.[hash][extname]' : '[name].[hash][extname]'),
        // 把体积大且很少变化的依赖拆成独立 vendor chunk，业务代码更新时仍可命中长缓存。
        manualChunks(id) {
          if (!id.includes('node_modules')) return undefined;
          if (/node_modules[\\/](react|react-dom|scheduler)[\\/]/.test(id)) return 'vendor-react';
          // 图标包与 antd 互相引用，合入同一 chunk 避免循环 chunk 警告。
          if (/node_modules[\\/](antd|@ant-design|rc-[^\\/]+|@rc-component)[\\/]/.test(id)) return 'vendor-antd';
          return 'vendor';
        },
      },
    },
  },
  server: {
    // 本地开发时把接口代理到默认端口的服务端，前端可独立热更新。
    proxy: {
      '/api': 'http://127.0.0.1:8787',
    },
  },
});
