FROM nginxinc/nginx-unprivileged:1-alpine
# Con ZETTEL_SERVER, la web reenvía /api a ese servidor. Sin él, la dirección se pone en los ajustes de la app.
ENV ZETTEL_SERVER="" NGINX_ENTRYPOINT_LOCAL_RESOLVERS=1
COPY nginx.conf.template /etc/nginx/templates/default.conf.template
COPY index.html manifest.webmanifest icon.png /usr/share/nginx/html/
COPY src /usr/share/nginx/html/src
COPY fonts /usr/share/nginx/html/fonts
COPY vendor /usr/share/nginx/html/vendor
COPY demo /usr/share/nginx/html/demo
EXPOSE 8080
