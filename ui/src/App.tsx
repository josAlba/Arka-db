import { useEffect, useState } from 'react'

import logoMark from '../../docs/brand/logo-mark.svg'
import { MapScreen } from './features/map/MapScreen'
import type { PingOutput } from './lib/contract'
import { isTauri, ping } from './lib/ipc'

type EngineState =
  | { kind: 'checking' }
  | { kind: 'ready'; ping: PingOutput }
  | { kind: 'browser' }
  | { kind: 'error'; message: string }

function engineText(engine: EngineState): string {
  switch (engine.kind) {
    case 'checking':
      return 'Conectando con el motor…'
    case 'ready':
      return `${engine.ping.app} ${engine.ping.version} · contrato ${engine.ping.contract}`
    case 'browser':
      return 'Vista de navegador · sin motor Tauri'
    case 'error':
      return `Motor sin respuesta · ${engine.message}`
  }
}

function EnginePill({ engine }: { engine: EngineState }) {
  const label = (() => {
    switch (engine.kind) {
      case 'checking':
        return 'Comprobando'
      case 'ready':
        return 'Motor conectado'
      case 'browser':
        return 'Navegador'
      case 'error':
        return 'Sin motor'
    }
  })()

  return (
    <span className={`engine-pill engine-pill--${engine.kind}`}>
      <span className="engine-pill__dot" aria-hidden="true" />
      {label}
    </span>
  )
}

export default function App() {
  const [engine, setEngine] = useState<EngineState>({ kind: 'checking' })

  useEffect(() => {
    if (!isTauri()) {
      setEngine({ kind: 'browser' })
      return
    }

    let active = true
    ping()
      .then((result) => {
        if (active) setEngine({ kind: 'ready', ping: result })
      })
      .catch((error: unknown) => {
        if (active) {
          setEngine({
            kind: 'error',
            message: error instanceof Error ? error.message : 'Error desconocido',
          })
        }
      })

    return () => {
      active = false
    }
  }, [])

  return (
    <div className="app-shell">
      <header className="app-header">
        <img
          className="app-header__mark"
          src={logoMark}
          alt=""
          width={32}
          height={32}
        />
        <div className="app-header__brand">
          <span className="app-header__name">Arka DB</span>
          <span className="app-header__tagline">El gestor de bases de datos que se ve</span>
        </div>
        <div className="app-header__spacer" />
        <EnginePill engine={engine} />
      </header>

      <MapScreen />

      <footer className="app-footer">
        <span className="app-footer__build">0.1.0 · Fundaciones</span>
        <span className="app-footer__engine" role="status" aria-live="polite">
          {engineText(engine)}
        </span>
      </footer>
    </div>
  )
}
