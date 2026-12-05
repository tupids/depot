require "http"
require "option_parser"
require "kemal"
require "yaml"
require "db"
require "sqlite3"
require "digest"
require "baked_file_handler"
require "baked_file_system"
require "log"
require "redis"
require "flib"
require "lru"
require "base58"

# require "./ext/kemal_custom_exception_handler"

require "./routing"
require "./config"
require "./jobs"
require "./utils/*"
require "./helpers/*"
require "./handlers/*"
require "./types/*"
require "./database/*"

module Patchy
end

{% if flag?(:patchy_minified_js) %}
  JS_PATH = "js-m"
{% else %}
  JS_PATH = "js"
{% end %}

# https://github.com/iv-org/invidious/blob/90e94d4e6cc126a8b7a091d12d7a5556bfe369d5/src/invidious.cr#L78
CURRENT_BRANCH  = {{ "#{`git branch | sed -n '/* /s///p'`.strip}" }}
CURRENT_COMMIT  = {{ "#{`git rev-list HEAD --max-count=1 --abbrev-commit`.strip}" }}
CURRENT_VERSION = {{ "#{`git log -1 --format=%ci | awk '{print $1}' | sed s/-/./g`.strip}" }}

# Taken from invidious!
# This is used to determine the `?v=` on the end of file URLs (for cache busting). We
# only need to expire modified assets, so we can use this to find the last commit that changes
# any assets
ASSET_COMMIT = {{ "#{`git rev-list HEAD --max-count=1 --abbrev-commit -- public/-/assets/`.strip}" }}

OptionParser.parse do |parser|
  parser.banner = "Patchy - A temporary and light file uploader"

  parser.on "-v", "--version", "Show version" do
    puts "Patchy #{CURRENT_VERSION} (#{CURRENT_COMMIT})"
    exit
  end
  parser.on "-h", "--help", "Show help" do
    puts parser
    exit
  end
  parser.on("--migrate", "Run any migrations (beta, use at your own risk!!)") do
    migrate
  end
end

def connect_to_db(config) : DB::Database
  sql = DB.open("sqlite3://#{config.storage.db}/db.sqlite3")
  sql.setup_connection do |conn|
    conn.exec "PRAGMA foreign_keys = ON"
  end

  sql
end

def setup_logging(config : Config)
  Log.setup do |log_config|
    backend = Log::IOBackend.new(formatter: Flib::Logger::FORMATTER)

    log_config.bind "*", config.log_level, backend
    log_config.bind "db.*", :none, backend
    log_config.bind "http.*", :none, backend
    log_config.bind "baked_file_handler.*", :none, backend
    log_config.bind "redis.*", :none, backend
    log_config.bind "lru_cache.*", config.log_level, backend
  end
end

def migrate : NoReturn
  # CONFIG is already initialized at startup (Utils::S3::Client reads it), so
  # calling Config.load again here would parse the config file a second time.
  setup_logging(CONFIG)
  Utils.create_dir(CONFIG.storage.db, "for database")

  sql = connect_to_db(CONFIG)
  Database::Migrations::Migrator.new(sql).migrate

  exit
rescue ex : DB::Error
  reason = ex.message.presence || ex.class.name
  Log.fatal &.emit("migration failed: #{reason}")
  exit
end

CONFIG = Config.load
setup_logging(CONFIG)

Kemal.config.port = CONFIG.server.port
Kemal.config.host_binding = CONFIG.server.host
Kemal.config.shutdown_message = false
Kemal.config.app_name = "Patchy"
Kemal.config.powered_by_header = false
Kemal.config.public_folder = "./public"
# Kemal DSL: https://crystaldoc.info/github/kemalcr/kemal/v1.9.0/toplevel.html#add_context_storage_type(type)-macro
add_context_storage_type(::UserSettings)

# Show current configuration
Log.trace &.emit("current configuration: \n#{CONFIG.to_yaml}")

Utils.create_dir(CONFIG.storage.db, "for database")
SQL = connect_to_db(CONFIG)

Utils.check_dependencies
Database::Migrations::Migrator.new(SQL).check_pending_migrations
Utils.create_dir(CONFIG.storage.files, "for files")
Utils.create_dir(CONFIG.storage.thumbnails, "for thumbnails")
Routing.register_all
Utils::Cache.init

{% if flag?(:release) || flag?(:production) %}
  Kemal.config.env = "production" if !ENV.has_key?("KEMAL_ENV")
{% end %}

Jobs.run

sleep
