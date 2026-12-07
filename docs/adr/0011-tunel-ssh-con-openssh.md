# ADR-0011 · Túnel SSH con el OpenSSH del sistema

- **Estado**: propuesta
- **Fecha**: 2026-12-07
- **Decisores**: mantenedor
- **Relacionado**: F-01.6, SDD 07

## Contexto
El SDD preveía `russh`. El cliente OpenSSH ya resuelve agente, claves, `~/.ssh/config`, huellas y algoritmos, y
está disponible en Linux, macOS y Windows 10+.

## Decisión
El túnel se abre ejecutando `ssh -N -L` sin shell. Contraseñas y frases llegan por `SSH_ASKPASS` (el propio
ejecutable), nunca como argumento. La huella usa `StrictHostKeyChecking=accept-new` (TOFU).

## Consecuencias
- **Positivas**: menos código criptográfico propio y compatibilidad con la configuración del usuario.
- **Negativas**: requiere `ssh` instalado (OpenSSH 8.4+ para contraseña); la huella nueva no se muestra para
  confirmarla; «verificar certificado» TLS no funciona todavía a través del túnel.
- **Neutrales**: el secreto viaja en una variable de entorno del proceso `ssh`.

## Alternativas consideradas
| Alternativa | Por qué no |
|---|---|
| `russh` | Reimplementa agente, formatos de clave y known_hosts |
