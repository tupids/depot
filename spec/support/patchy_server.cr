require "http/client"
require "socket"
require "file_utils"
require "json"
require "db"
require "sqlite3"

# Boots the real `patchy` binary inside a throwaway directory and talks to it
# over HTTP. That way the specs exercise what a deployment actually runs:
# config loading, migrations, routing, sqlite and the file handlers.
module PatchyTest
  extend self

  ROOT     = File.expand_path("../..", __DIR__)
  BIN      = File.join(ROOT, "spec", ".tmp", "patchy-test")
  LINK_ENV = "PATCHY_LINK_FLAGS"

  # Result of a request sent over a raw socket, needed for chunked bodies.
  record RawResponse, status : Int32, body : String

  def binary : String
    build
    BIN
  end

  def build : Nil
    return if fresh?

    Dir.mkdir_p(File.dirname(BIN))
    args = ["build", File.join(ROOT, "src", "patchy.cr"), "-o", BIN, "--error-trace"]
    if flags = ENV[LINK_ENV]?
      args << "--link-flags" << flags
    end

    status = Process.run("crystal", args, chdir: ROOT, output: Process::Redirect::Inherit, error: Process::Redirect::Inherit)
    raise "failed to build #{BIN} for the specs" unless status.success?
  end

  private def fresh? : Bool
    return false unless File.exists?(BIN)

    bin_mtime = File.info(BIN).modification_time
    Dir.glob(File.join(ROOT, "src", "**", "*.cr")).each do |source|
      return false if File.info(source).modification_time > bin_mtime
    end

    true
  end

  # Crystal has no Dir.mktmpdir; keep every run under spec/.tmp so nothing
  # outside the checkout is touched and --keep flag can inspect it.
  def mktempdir : String
    root = File.join(ROOT, "spec", ".tmp")
    Dir.mkdir_p(root)

    loop do
      path = File.join(root, "run-#{Random::Secure.hex(6)}")
      next if Dir.exists?(path)

      Dir.mkdir_p(path)
      return path
    end
  end

  # A file from spec/ (empty.jpg, ...) as raw bytes.
  def fixture(name : String) : Bytes
    File.read(File.join(ROOT, "spec", name)).to_slice
  end

  def api_headers(api_key : String?) : HTTP::Headers
    headers = HTTP::Headers.new
    headers["X-Api-Key"] = api_key if api_key
    headers
  end

  def json_headers(api_key : String? = nil) : HTTP::Headers
    headers = api_headers(api_key)
    headers["Content-Type"] = "application/json"
    headers
  end

  def free_port : Int32
    server = TCPServer.new("127.0.0.1", 0)
    port = server.local_address.port
    server.close
    port
  end

  # A body for `POST /upload` with one part per entry.
  def multipart(files : Array({String, Bytes})) : {String, String}
    boundary = "----patchyspec#{Random::Secure.hex(8)}"
    io = IO::Memory.new

    files.each do |filename, data|
      io << "--" << boundary << "\r\n"
      io << "Content-Disposition: form-data; name=\"file\"; filename=\"" << filename << "\"\r\n"
      io << "Content-Type: application/octet-stream\r\n\r\n"
      io.write(data)
      io << "\r\n"
    end

    io << "--" << boundary << "--\r\n"
    {io.to_s, "multipart/form-data; boundary=#{boundary}"}
  end

  def raw_request(port : Int32, method : String, path : String, headers : Hash(String, String), body : Bytes, chunked : Bool = false) : RawResponse
    socket = TCPSocket.new("127.0.0.1", port, connect_timeout: 2.seconds)

    request = String.build do |io|
      io << method << " " << path << " HTTP/1.1\r\n"
      io << "Host: 127.0.0.1:" << port << "\r\n"
      headers.each { |name, value| io << name << ": " << value << "\r\n" }
      io << "Transfer-Encoding: chunked\r\n" if chunked
      io << "Content-Length: " << body.size << "\r\n" unless chunked
      io << "Connection: close\r\n\r\n"
    end
    socket.write(request.to_slice)

    if chunked
      offset = 0
      while offset < body.size
        chunk = body[offset, Math.min(65536, body.size - offset)]
        socket << chunk.size.to_s(16) << "\r\n"
        socket.write(chunk)
        socket << "\r\n"
        offset += chunk.size
      end
      socket << "0\r\n\r\n"
    else
      socket.write(body)
    end
    socket.flush

    raw = socket.gets_to_end
    socket.close

    parse_response(raw)
  end

  def parse_response(raw : String) : RawResponse
    head, _, body = raw.partition("\r\n\r\n")
    lines = head.split("\r\n")
    status = lines.empty? ? 0 : lines.first.split(' ')[1].to_i
    chunked = lines.any? { |line| line.downcase.starts_with?("transfer-encoding:") && line.downcase.includes?("chunked") }

    RawResponse.new(status: status, body: chunked ? decode_chunked(body) : body)
  end

  private def decode_chunked(body : String) : String
    out = IO::Memory.new
    rest = body

    loop do
      index = rest.index("\r\n")
      break unless index

      size = rest[0, index].split(';').first.to_i(16)
      break if size <= 0

      start = index + 2
      out.write(rest.to_slice[start, size])

      rest = rest[(start + size + 2)..]? || ""
      break if rest.empty?
    end

    out.to_s
  end

  # The config the specs run against. `port` is filled in by the server.
  def config_yml(port : Int32,
                 size_limit : Int32 = 1,
                 files_per_ip : Int32 = 0,
                 rate_limit_period : Int32 = 600,
                 delete_key_length : Int32 = 10,
                 admin_enabled : Bool = false,
                 admin_api_key : String = "",
                 checksums : Bool = false) : String
    <<-YAML
      colorize_logs: false
      log_level: "warn"
      storage:
        files: "./data/files"
        thumbnails: "./data/thumbnails"
        db: "./data/db"
      rate_limits:
        enabled: #{files_per_ip > 0}
        files_per_ip: #{files_per_ip}
        rate_limit_period: #{rate_limit_period}
      uploads:
        filename_length: 5
        size_limit: #{size_limit}
        enable_checksums: #{checksums}
        log_ip_address: false
        blocked_extensions:
          - "exe"
        deletion:
          delete_files_after: 168
          delete_files_check: 1800
          delete_key_length: #{delete_key_length}
        magic_bytes:
          buffer_size: 131072
      server:
        port: #{port}
        host: "127.0.0.1"
      admin:
        enabled: #{admin_enabled}
        api_key: "#{admin_api_key}"
      YAML
  end

  class Server
    getter port : Int32
    getter dir : String

    def initialize(&config : Int32 -> String)
      @port = PatchyTest.free_port
      @dir = PatchyTest.mktempdir
      Dir.mkdir_p(File.join(@dir, "config"))
      File.write(File.join(@dir, "config", "config.yml"), config.call(@port))

      @log_path = File.join(@dir, "server.log")
      log = File.open(@log_path, "w")
      @process = Process.new(PatchyTest.binary, output: log, error: log, chdir: @dir)
      log.close

      wait_until_ready
    end

    def url : String
      "http://127.0.0.1:#{@port}"
    end

    def db_path : String
      File.join(@dir, "data", "db", "db.sqlite3")
    end

    def files_dir : String
      File.join(@dir, "data", "files")
    end

    def stored_files : Array(String)
      Dir.glob(File.join(files_dir, "*")).map { |path| File.basename(path) }
    end

    def log : String
      File.exists?(@log_path) ? File.read(@log_path) : ""
    end

    def db(&)
      DB.open("sqlite3://#{db_path}") { |database| yield database }
    end

    def get(path : String, headers : HTTP::Headers = HTTP::Headers.new) : HTTP::Client::Response
      HTTP::Client.get("#{url}#{path}", headers: headers)
    end

    # Raw GET: HTTP::Client transcodes the body to UTF-8 when the response
    # declares a charset, which blows up on binary files.
    def raw_get(path : String) : PatchyTest::RawResponse
      PatchyTest.raw_request(@port, "GET", path, {} of String => String, Bytes.empty)
    end

    def post(path : String, body : String = "", headers : HTTP::Headers = HTTP::Headers.new) : HTTP::Client::Response
      HTTP::Client.post("#{url}#{path}", headers: headers, body: body)
    end

    def upload(files : Array({String, Bytes})) : HTTP::Client::Response
      body, content_type = PatchyTest.multipart(files)
      headers = HTTP::Headers.new
      headers["Content-Type"] = content_type
      HTTP::Client.post("#{url}/upload", headers: headers, body: body)
    end

    # Sends only the headers of an oversized upload. The server has to refuse it
    # from Content-Length alone instead of waiting for (and buffering) the body.
    def upload_headers_only(content_length : Int32) : PatchyTest::RawResponse
      socket = TCPSocket.new("127.0.0.1", @port, connect_timeout: 2.seconds)
      socket << "POST /upload HTTP/1.1\r\n"
      socket << "Host: 127.0.0.1:" << @port << "\r\n"
      socket << "Content-Type: multipart/form-data; boundary=x\r\n"
      socket << "Content-Length: " << content_length << "\r\n"
      socket << "Connection: close\r\n\r\n"
      socket.flush

      raw = socket.gets_to_end
      socket.close
      PatchyTest.parse_response(raw)
    end

    def upload_chunked(files : Array({String, Bytes})) : PatchyTest::RawResponse
      body, content_type = PatchyTest.multipart(files)
      PatchyTest.raw_request(@port, "POST", "/upload", {"Content-Type" => content_type}, body.to_slice, chunked: true)
    end

    def stop : Nil
      return if @stopped
      @stopped = true

      @process.terminate unless @process.terminated?
      40.times do
        break if @process.terminated?
        sleep 50.milliseconds
      end
      @process.signal(Signal::KILL) unless @process.terminated?
      begin
        @process.wait
      rescue
      end

      FileUtils.rm_rf(@dir) if !ENV["PATCHY_KEEP_LOGS"]?
    end

    private def wait_until_ready : Nil
      200.times do
        raise "patchy exited while starting up:\n#{log}" if @process.terminated?

        begin
          socket = TCPSocket.new("127.0.0.1", @port, connect_timeout: 0.2)
          socket.close
          return
        rescue
        end

        sleep 50.milliseconds
      end

      raise "patchy never started listening on port #{@port}:\n#{log}"
    end
  end

  # Runs the binary until it exits, for the boot time checks (bad config etc).
  def run_to_completion(&config : Int32 -> String) : {Process::Status, String}
    dir = mktempdir
    Dir.mkdir_p(File.join(dir, "config"))
    File.write(File.join(dir, "config", "config.yml"), config.call(free_port))
    log_path = File.join(dir, "server.log")

    log = File.open(log_path, "w")
    status = Process.run(binary, output: log, error: log, chdir: dir)
    log.close

    output = File.exists?(log_path) ? File.read(log_path) : ""
    FileUtils.rm_rf(dir) unless ENV["PATCHY_KEEP_LOGS"]?
    {status, output}
  end
end
