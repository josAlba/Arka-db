// Estados del mapa de inicio (F-03.4). El estado nunca depende solo del color.

export const SERVER_STATUSES = [
  'online',
  'connecting',
  'querying',
  'idle',
  'slow',
  'read-only',
  'error',
  'offline',
  'disabled',
] as const

export type ServerStatus = (typeof SERVER_STATUSES)[number]

export interface ServerStatusInfo {
  label: string
  description: string
  actionable: boolean
}

export const SERVER_STATUS_INFO: Record<ServerStatus, ServerStatusInfo> = {
  online: {
    label: 'En línea',
    description: 'Responde y acepta consultas',
    actionable: true,
  },
  connecting: {
    label: 'Conectando',
    description: 'Estableciendo la conexión',
    actionable: false,
  },
  querying: {
    label: 'Consultando',
    description: 'Hay una consulta en curso',
    actionable: true,
  },
  idle: {
    label: 'Inactivo',
    description: 'Conectado, sin actividad reciente',
    actionable: true,
  },
  slow: {
    label: 'Lenta',
    description: 'La latencia supera el umbral',
    actionable: true,
  },
  'read-only': {
    label: 'Solo lectura',
    description: 'Las escrituras están bloqueadas',
    actionable: true,
  },
  error: {
    label: 'Con error',
    description: 'La última operación falló',
    actionable: true,
  },
  offline: {
    label: 'Sin conexión',
    description: 'No se puede alcanzar el servidor',
    actionable: false,
  },
  disabled: {
    label: 'Deshabilitado',
    description: 'La conexión está pausada',
    actionable: false,
  },
}

export function statusLabel(status: ServerStatus): string {
  return SERVER_STATUS_INFO[status].label
}

export function isStatusActionable(status: ServerStatus): boolean {
  return SERVER_STATUS_INFO[status].actionable
}
