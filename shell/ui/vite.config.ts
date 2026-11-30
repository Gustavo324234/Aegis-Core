import { defineConfig, type Plugin } from 'vite'
import react from '@vitejs/plugin-react'
import fs from 'fs'
import path from 'path'

const backendPort = process.env.VITE_AEGIS_PORT || '8000'
const devPort = Number(process.env.VITE_DEV_PORT || 5173)

function aegisSandboxSetupPlugin(): Plugin {
  return {
    name: 'aegis-sandbox-setup',
    configureServer(server) {
      server.middlewares.use('/__aegis_local_setup', (_req, res) => {
        res.setHeader('Content-Type', 'application/json')
        try {
          const setupFile = path.resolve(__dirname, '../../tools/agent_sandbox/server_data/setup_url.txt')
          if (fs.existsSync(setupFile)) {
            const raw = fs.readFileSync(setupFile, 'utf-8').trim()
            const match = raw.match(/setup_token=([A-Za-z0-9_-]+)/)
            res.end(JSON.stringify({ setup_token: match ? match[1] : null }))
            return
          }
        } catch {
          // ignore
        }
        res.end(JSON.stringify({ setup_token: null }))
      })
    },
  }
}

export default defineConfig({
  plugins: [react(), aegisSandboxSetupPlugin()],
  resolve: {
    alias: {
      '@': path.resolve(__dirname, './src'),
    },
  },
  server: {
    port: devPort,
    strictPort: true,
    proxy: {
      '/api': {
        target: `http://127.0.0.1:${backendPort}`,
        changeOrigin: true,
      },
      '/health': {
        target: `http://127.0.0.1:${backendPort}`,
        changeOrigin: true,
      },
      '/ws': {
        target: `ws://127.0.0.1:${backendPort}`,
        ws: true,
        changeOrigin: true,
      },
    },
  },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    rolldownOptions: {
      output: {
        codeSplitting: {
          groups: [
            {
              name: 'react-vendor',
              test: /[\\/]node_modules[\\/](react|react-dom|scheduler)[\\/]/,
            },
            {
              name: 'motion-vendor',
              test: /[\\/]node_modules[\\/]framer-motion[\\/]/,
            },
            {
              name: 'markdown-vendor',
              test: /[\\/]node_modules[\\/](react-markdown|remark-|rehype-|unified|mdast-|micromark|hast-|unist-|vfile|property-information|comma-separated-tokens|space-separated-tokens|decode-named-character-reference|character-entities)/,
            },
            {
              name: 'icons-vendor',
              test: /[\\/]node_modules[\\/]lucide-react[\\/]/,
            },
          ],
        },
      },
    },
  },
})
