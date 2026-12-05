# Patchy

<!-- [![Estado de la traducción](https://translate.codeberg.org/widget/patchy/svg-badge.svg)](https://translate.codeberg.org/engage/patchy) [![Estado de la traducción](https://translate.codeberg.org/widget/patchy/language-badge.svg)](https://translate.codeberg.org/engage/patchy) -->

[English 🇬🇧](./README.md) [На русском 🇷🇺](./README-ru.md)

---

Un servicio para subir archivos temporalmente, fácil de alojar, que hice para
sustituir a [Uguu](https://github.com/nokonoko/uguu), que es difícil de alojar
debido a PHP.

Usa poca memoria, funciona sin JS, puede utilizarse con otros programas como
Chatterino2 y ShareX, y ofrece otras funciones que se enumeran a continuación.

## Instancias

Hay una instancia de este software en funcionamiento en
[patchy.moe](https://patchy.moe)

Si quieres usar otra instancia de Patchy, aquí puedes encontrar una lista:
<https://codeberg.org/Fijxu/patchy-instances>

## ¿Por qué se llama Patchy?

Al principio quería llamarlo «Patchouli», por
[Patchouli Knowledge](https://en.touhouwiki.net/wiki/Patchouli_Knowledge), pero
ya había algunos proyectos que usaban ese nombre, probablemente por la misma
razón que yo (les gusta Touhou). Así que me decidí por **Patchy**, que es como
[Remi](https://en.touhouwiki.net/wiki/Remilia_Scarlet) llama a Patchouli.

Entonces, ¿por qué se llama Patchy y qué tiene que ver con un servicio para
subir archivos? Piénsalo: Patchy es bibliotecaria; los libros serían los
archivos y Patchy, el programa que los administra ;)

<img src="./screenshots/patchy.jpg" height="500px" />

> <https://safebooru.org/index.php?page=post&s=view&id=905633>

## Capturas de pantalla

### JavaScript activado

![Patchy](./screenshots/demo.png)

### JavaScript desactivado

![Patchy sin JavaScript](./screenshots/demo-nojs.png)

## Funciones

- Subidas temporales de archivos, como en Uguu
- Enlace para eliminar archivos (no disponible sin JS hasta que encuentre la
  forma de implementarlo)
- Compatibilidad con Chatterino y ShareX
- Miniaturas para agentes de usuario de OpenGraph (requiere tener instalado
  `ffmpeg`, desactivado de forma predeterminada)
- Límites de frecuencia para las subidas de archivos (según la dirección IP)
- [Pequeña API de administración](./src/routes/admin/) que permite eliminar
  archivos, obtener información sobre ellos, ver los archivos almacenados en la
  caché de RAM y más (debe activarse en la configuración)
- Compatibilidad con sockets Unix, por si no quieres lidiar con toda la
  sobrecarga de TCP
- Detección automática del protocolo (HTTPS o HTTP)
- Almacenamiento de archivos en caché en memoria para reducir la carga de la
  unidad mediante
  [LRU](https://en.wikipedia.org/wiki/Cache_replacement_policies#LRU).
  Encontrarás más información en
  [config.example.yml](./config/config.example.yml)
- Bajo consumo de memoria: entre 6 MB en reposo y 40 MB mientras se sube o se
  recupera un archivo. Depende del tráfico, de si la caché está activada y de si
  está habilitado el cálculo de sumas de comprobación (checksums).
- Compatibilidad **experimental** con buckets S3 (las miniaturas de OpenGraph no
  están disponibles; probado con [Minio](https://min.io))
- Compatibilidad con traducciones (por ahora, solo inglés, español y ruso)
- Bloqueo de VPN (no es realmente necesario, pero aun así es un buen añadido)
  (**En curso**)

## Tareas pendientes

<https://codeberg.org/Fijxu/patchy/issues/9>.

## Documentación

[./docs](./docs/)

## Réplicas del repositorio

El código fuente de Patchy está alojado actualmente en:

- <https://git.nadeko.net/Fijxu/patchy>
- <https://codeberg.org/Fijxu/patchy>
- <https://app.radicle.xyz/nodes/iris.radicle.xyz/rad:z2n2ykznv2cwJZNTfbQUcvUECxPBq>

## Cómo alojar Patchy

### Contenedores

Patchy publica imágenes en dos registros de contenedores: `git.nadeko.net`
(este, por supuesto) y `quay.io`. Puedes usar el registro de imágenes que
prefieras.

- `git.nadeko.net/fijxu/patchy:latest`
- `quay.io/fijxu/patchy:latest`

#### Docker Compose / Podman Compose

- Crea una carpeta con el nombre que quieras
- Descarga el archivo [docker-compose.yml](./docker-compose.yml) en la carpeta
  que creaste
- **Si usas Docker**, crea la carpeta de datos con
  `mkdir ./data && sudo chown -R 10000:10000 ./data`
- Ejecútalo con `docker compose up` si usas Docker o con `podman compose up` si
  usas Podman. Si todo funciona bien, puedes añadir el argumento `-d` para dejar
  el contenedor ejecutándose en segundo plano

#### Kubernetes

> [!NOTE] > > PENDIENTE.

### Nativo (compilándolo tú mismo)

- Crea un usuario para el servicio: `sudo useradd -u 10000 patchy` (puedes usar
  el nombre de usuario que quieras)
- Clona este repositorio en una ruta como `/opt/patchy`
- Instala Crystal y compila el servicio con `shards build --release`
- Modifica el archivo de configuración `./config/config.yml` según tus
  necesidades.
- Configura un servicio de systemd para mantener el servicio en ejecución. Copia
  [patchy.service](./patchy.service) en `/etc/systemd/system/patchy.service`
- Asigna permisos sobre la carpeta `/opt/patchy` al usuario `patchy` con
  `sudo chown -R 10000:10000 /opt/patchy`
- Inicia el servicio con `sudo systemctl start patchy`

> [!WARNING] > > Esto no se ha probado. Si tienes algún problema, ¡abre una
> incidencia!

## Bloque de servidor de NGINX

Suponiendo que ya usas NGINX y sabes cómo funciona, puedes utilizar este ejemplo
de bloque de servidor.

```nginx
server {
  # Puedes dejar el dominio con el prefijo `~.` si quieres
  # permitir que los usuarios usen cualquier dominio para subir y recupera
  # archivos, como xdxd.example.com o lolol.example.com # Esto solo funcionará si
  # tienes un dominio y un certificado comodín.
  server_name ~.example.com example.com;

  location / {
    proxy_pass http://127.0.0.1:8080;
    # Si quieres usar un socket UNIX en su lugar
    # proxy_pass http://unix:/tmp/patchy.sock;
    proxy_set_header X-Forwarded-For   $proxy_add_x_forwarded_for;
    proxy_set_header X-Forwarded-Proto $scheme;
    proxy_set_header X-Forwarded-Host  $host;
    proxy_pass_request_headers      on;
  }

  # Este valor debe coincidir con uploads.size_limit (en config/config.yml)
  client_max_body_size 512M;

  listen 443 ssl;
  http2 on;
}
```

<!--

## Traducciones

Si Patchy aún no está disponible en tu idioma, no dudes en traducirlo: <https://translate.codeberg.org/projects/patchy/patchy> (se necesita una cuenta de Codeberg).

[![Estado de la traducción](https://translate.codeberg.org/widget/patchy/multi-auto.svg)](https://translate.codeberg.org/engage/patchy)

-->

## Desarrollo

Patchy utiliza el gestor de paquetes Nix como entorno principal de desarrollo
para instalar todas las dependencias y herramientas de desarrollo que puedes
encontrar en [mod.nix](./mod.nix)

`make fmt` formatea el código y `make lint` ejecuta el linter. Ambos también se
ejecutan como hooks de git antes de un commit, una vez que los activas con
`tupids hooks`.

### Preparar el entorno de desarrollo

> [!NOTE] > > PENDIENTE.
