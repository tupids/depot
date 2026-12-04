require "./macros"
require "./exceptions"
require "./routes/**"
require "./operations/*"

module Kemal
  class Router
    {% for http_method in {"get", "post", "delete", "options", "patch", "put"} %}

    macro {{ http_method.id }}(path, controller, method = :handle)
      unless Kemal::Utils.path_starts_with_slash?(\{{path}})
        raise Kemal::Exceptions::InvalidPathStartException.new({{ http_method }}, \{{path}})
      end

      add_route({{ http_method.upcase }}, \{{path}}) do |env|
        \{{ controller }}.\{{ method.id }}(env)
      end
    end

    {% end %}
  end
end

module Routing
  Log   = ::Log.for(self)
  LogRL = Log.for("rate_limits")
  extend self

  before_all do |env|
    env.set "host", env.request.headers["X-Forwarded-Host"]? || env.request.headers["Host"]? || nil
    env.set "scheme", env.request.headers["X-Forwarded-Proto"]? || "http"
    # https://developer.mozilla.org/en-US/docs/Web/HTTP/Reference/Headers/X-Forwarded-For
    # The HTTP X-Forwarded-For (XFF) request header is a de-facto standard header for
    # identifying the originating IP address of a client connecting to a web server
    # through a proxy server.
    env.set "ip", env.request.headers["X-Real-IP"]? || env.request.headers["X-Forwarded-For"]? || env.request.remote_address.as?(Socket::IPAddress).try &.address || nil
    env.set "user_agent", env.request.headers["User-Agent"]?

    user_settings = ::UserSettings.from_json("{}")
    begin
      if prefs_cookie = env.request.cookies["PREFS"]?
        user_settings = ::UserSettings.from_json(URI.decode_www_form(prefs_cookie.value))
      end
    rescue
      user_settings = ::UserSettings.from_json("{}")
    end

    env.set "user_settings", user_settings

    env.response.headers["Content-Security-Policy"] = {
      "sandbox allow-popups allow-popups-to-escape-sandbox allow-downloads allow-scripts allow-same-origin allow-forms",
      "default-src 'self'",
      "script-src 'self' 'unsafe-inline'",
      "img-src 'self' data:",
      "media-src 'self' data:",
      "style-src 'self' 'unsafe-inline'",
      "font-src 'self' data:",
      "connect-src 'self'",
    }.join(";")

    if CONFIG.server.no_robots
      env.response.headers["X-Robots-Tag"] = "none"
    end
  end

  private def before_upload(env : HTTP::Server::Context) : Nil
    tor_exit_nodes = Utils::IpBlocks::Tor.exit_nodes
    vpn_ip_addresses = Utils::IpBlocks::VPN.ips
    ip = Headers.ip_addr
    api_key = env.request.headers["X-Api-Key"]?

    # Skips Tor blocking and Rate limits if the API key matches
    return if api_key == CONFIG.admin.api_key

    if tor_exit_nodes.includes?(ip)
      ee 401, "The administrator has blocked Tor exit nodes for uploading files"
    end

    if vpn_ip_addresses.includes?(ip)
      ee 401, "The administrator has blocked your VPN provider for uploading files"
    end

    if (CONFIG.uploads.log_ip_address || CONFIG.rate_limits.enabled) && !ip
      ee 401, "X-Real-IP header not present. Contact the admin to fix this!"
    end

    if CONFIG.rate_limits.enabled && CONFIG.rate_limits.files_per_ip > 0
      ip_info = Database::IPS.select(ip)
      LogRL.trace &.emit("getting saved ip information", ip_info: ip_info.to_json)
      return if ip_info.nil?

      time_since_first_upload = Time.utc.to_unix - ip_info.date
      seconds_until_unban = ip_info.date - Time.utc.to_unix + CONFIG.rate_limits.rate_limit_period

      if time_since_first_upload > CONFIG.rate_limits.rate_limit_period
        Database::IPS.delete(ip_info.ip)
      end

      if ip_info.count >= CONFIG.rate_limits.files_per_ip && time_since_first_upload < CONFIG.rate_limits.rate_limit_period
        Log.debug &.emit("upload rejected, IP '#{ip_info.ip}' has been rate limited", seconds_until_unban: seconds_until_unban)
        ee 401, "Rate limited! Try again in #{seconds_until_unban} seconds"
      end
    end
  end

  before_post "/upload" { |env| before_upload(env) }
  before_post "/-/upload" { |env| before_upload(env) }

  def register_all
    public = Kemal::Router.new

    public.namespace "/" do
      # Views
      get "/", Routes::Views, :index
      get "/:filename", Routes::Views, :show_file
      get "/-/info/configs", Routes::Views, :uploader_configs
      get "/-/info/history", Routes::Views, :upload_history
      get "/-/settings", Routes::Views, :settings
      get "/-/admin", Routes::Views, :admin

      # Reserved path
      # get "/-/admin/settings", Routes::Views, :admin
      get "/-/login", Routes::Views, :login
      get "/-/reportabuse", Routes::Views, :reportabuse

      # Upload
      post "/upload", Routes::Upload, :upload
      post "/-/upload", Routes::Upload, :upload

      # Retrieve
      get "/-/file/:filename", Routes::Retrieve, :retrieve_file
      get "/-/thumbnail/:thumbnail", Routes::Retrieve, :retrieve_thumbnail

      # Delete
      get "/-/delete", Routes::Delete, :delete_file

      # Misc
      get "/-/api/stats", Routes::Misc, :stats
      get "/-/healthz", Routes::Misc, :healthz
      get "/-/info/sharex.sxcu", Routes::Misc, :sharex_config

      # User settings
      post "/-/settings/update_settings", Routes::UserSettings, :update_settings

      if CONFIG.cors.enabled
        paths = CONFIG.cors.paths
        paths.each do |path|
          options path, Handlers::Options, :options
        end
      end
    end

    mount "/", public

    register_admin if CONFIG.admin.enabled
  end

  def register_admin
    admin = Kemal::Router.new

    admin.namespace "/-/api/admin" do
      before do |env|
        env.response.content_type = "application/json"
        api_key = env.request.headers["X-Api-Key"]?

        if api_key != CONFIG.admin.api_key
          res = {"error" => "Wrong API Key"}.to_json
          halt env, status_code: 401, response: res
        end
      end

      post "/delete", Routes::Admin, :delete_file
      post "/fileinfo", Routes::Admin, :retrieve_file_info
      get "/allfiles", Routes::Admin, :retrieve_all_files
      get "/torexitnodes", Routes::Admin, :tor_exit_nodes
      get "/vpnips", Routes::Admin, :vpn_ips
      get "/cachedfiles", Routes::Admin, :cached_files
    end

    mount "", admin
  end
end
