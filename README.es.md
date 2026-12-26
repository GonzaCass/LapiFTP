[English](README.md) | **Español**

# LapiFTP

Gestor de archivos por FTP, FTPS y SFTP para Windows, pensado para quien se conecta a muchos equipos: consolas, PCs, NAS, Raspberry, servidores y celulares. Funciona en Windows 10 y 11.

![LapiFTP](docs/screenshot.png)

## Funciones

- **Dispositivos guardados con su ícono**: 31 dibujos (PlayStation, Xbox, Nintendo, Steam Deck, PC, NAS, router y más), color propio o tu imagen. Se ordenan en grupos y favoritos, y muestran cuáles están encendidos en tu red.
- **Carpetas favoritas**: marcalas con la estrella, en el dispositivo o en tu PC. Las de tus dispositivos también aparecen en el inicio y se abren con un clic.
- **Cuánto ocupa todo**: el tamaño de cada archivo y también de cada carpeta, y el espacio libre del disco de cada lado. En SFTP se ve libre y total; en FTP depende de que el servidor lo informe.
- **Guardado por nombre**: si agregás un equipo por IP, LapiFTP busca su nombre en la red y lo sigue encontrando aunque cambie la IP.
- **Valores listos para cada equipo**: al elegir una consola se completan el protocolo, el puerto y la cantidad de transferencias habituales.
- **Dos paneles**: tu PC de un lado y el dispositivo del otro. Arrastrá archivos entre ellos o desde el Explorador de Windows, compará carpetas y navegá en paralelo. Para cambiar algo de carpeta en el mismo dispositivo, arrastralo a otra carpeta o usá Ctrl+X y Ctrl+V: no se vuelve a transferir. Los botones del costado del mouse van atrás y adelante en el panel que está debajo del puntero.
- **De un dispositivo a otro**: poné otro equipo en el panel izquierdo y arrastrá entre los dos, por ejemplo de la consola al NAS. Pasa por la memoria de tu PC sin ocupar su disco, y también sirve para copiar entre discos del mismo equipo, como de un USB al interno.
- **Varios dispositivos a la vez**, y podés seguir navegando mientras transfiere.
- **Cola de transferencias** que se puede pausar, cerrar y seguir otro día desde donde quedó cada archivo. Reintenta si se corta la conexión, limita la velocidad y pregunta antes de reemplazar.
- **Edición directa**: abrís un archivo del dispositivo y se sube cada vez que lo guardás.
- **Importa tus conexiones de FileZilla**.
- **Actualización automática**: consulta GitHub Releases e instala la versión nueva con un clic.

![Dispositivo](docs/device.png)

![Copiar de un dispositivo a otro](docs/relay.png)

![Agregar un dispositivo](docs/add.png)

## Para tener en cuenta

- FTP simple no cifra nada, y es lo que usan la mayoría de las consolas. Usalo solo dentro de tu red.
- Las contraseñas se guardan cifradas con tu cuenta de Windows (DPAPI).
- La primera vez que te conectás a un equipo cifrado ves su huella, y LapiFTP avisa si después cambia.
- No todos los equipos informan un nombre en la red, sobre todo las consolas. Esos se guardan por IP: para que no cambie, reservala en el router.
- Algunos servidores no permiten continuar un archivo cortado. En ese caso empieza de nuevo.
- Las transferencias de conexiones rápidas que no guardaste se pierden al cerrar.

## Descarga

Bajá `LapiFTP-Setup-0.6.1.exe` desde [Releases](https://github.com/GonzaCass/LapiFTP/releases/latest). Se instala para tu usuario en `%LOCALAPPDATA%\Programs\LapiFTP`, sin permisos de administrador. También está el portable `LapiFTP-0.6.1-portable-windows-x64.exe`.

**Requisitos**: Windows 10 u 11 (x64) con WebView2, que viene con Windows 11 y con Edge.

## Compilar

Hacen falta Rust (`x86_64-pc-windows-msvc`), Node e [Inno Setup 6](https://jrsoftware.org/isinfo.php).

```powershell
./build.ps1
```

El portable y el instalador quedan en `dist/`. La interfaz se hace con React y Tailwind desde `web/`; su resultado está incluido en el repositorio, así que `cargo build --release` funciona sin Node. Con `npm run dev` dentro de `web/` se abre en el navegador con datos inventados.

`cargo test` corre las pruebas unitarias. `tests/servers.py` levanta servidores FTP, FTPS y SFTP locales (necesita `pyftpdlib`, `pyopenssl` y `paramiko`) y `tests/probar.sh` corre las pruebas en vivo contra ellos.

## Licencia

[MIT](LICENSE)
