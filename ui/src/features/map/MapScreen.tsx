import { useId, useState } from 'react'

import brandLogo from '../../../../docs/brand/logo.svg'

/**
 * Pantalla de inicio (F-03): columna izquierda con servidores, mapa central sin aristas
 * e inspector. En las fundaciones muestra el estado vacío: todavía no hay conexiones.
 */
export function MapScreen() {
  const [search, setSearch] = useState('')
  const searchId = useId()

  return (
    <div className="app-body">
      <aside className="server-column" aria-label="Servidores">
        <div className="column-header">
          <h2>Servidores</h2>
          <span className="count-badge" aria-label="0 servidores">
            0
          </span>
        </div>

        <div className="column-search">
          <label className="arka-sr-only" htmlFor={searchId}>
            Buscar servidores
          </label>
          <input
            id={searchId}
            className="field"
            type="search"
            value={search}
            onChange={(event) => setSearch(event.target.value)}
            placeholder="Buscar por nombre, host o motor"
            autoComplete="off"
          />
        </div>

        <div className="column-scroll">
          <div className="column-empty">
            <p className="column-empty__title">Aún no hay servidores</p>
            <p className="column-empty__text">
              Crea una conexión y aparecerá aquí, agrupada por entorno.
            </p>
          </div>
        </div>

        <div className="column-footer">
          <button
            type="button"
            className="button button--ghost"
            disabled
            title="Disponible en la siguiente entrega"
          >
            + Nueva conexión
          </button>
        </div>
      </aside>

      <main className="map-canvas arka-canvas" aria-label="Mapa de servidores y bases de datos">
        <div className="map-empty">
          <img
            className="map-empty__logo"
            src={brandLogo}
            alt="Arka DB"
            width={148}
            height={148}
          />
          <p className="eyebrow">Mapa de inicio</p>
          <h1>Tu mapa de datos</h1>
          <p className="map-empty__lead">
            Servidores y bases en un lienzo, <strong>sin líneas</strong>: el estado se lee
            por color, insignia y posición.
          </p>
          <button
            type="button"
            className="button button--primary"
            disabled
            aria-describedby="map-empty-hint"
            title="Disponible en la siguiente entrega"
          >
            Crear mi primera conexión
          </button>
          <p className="map-empty__hint" id="map-empty-hint">
            Fundaciones 0.1.0 · SQLite será el primer motor conectado.
          </p>
        </div>
      </main>

      <aside className="inspector" aria-label="Inspector del servidor">
        <h2 className="inspector__title">Inspector</h2>
        <p className="inspector__empty">
          Selecciona un servidor para ver salud, versiones, conexiones y consultas.
        </p>
        <dl className="inspector__facts">
          <div>
            <dt>Selección</dt>
            <dd>Ninguna</dd>
          </div>
          <div>
            <dt>Modo</dt>
            <dd>—</dd>
          </div>
          <div>
            <dt>Último error</dt>
            <dd>—</dd>
          </div>
        </dl>
      </aside>
    </div>
  )
}
