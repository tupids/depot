module Operations
  extend self

  class Upload
    @uploaded_file : HTTP::FormData::Part
    @ip_addr : String?
    getter fileinfo : Fileinfo = Fileinfo.new
    @user_settings : ::UserSettings

    def initialize(@uploaded_file, @ip_addr, @user_settings)
      @fileinfo.uploaded_at = Time.utc.to_unix
    end

    private def generate_checksum(file_path : String) : Nil
      if CONFIG.uploads.enable_checksums
        @fileinfo.checksum = Utils::Hashing.hash_file(file_path)
      end
    end

    private def writefile : Nil
      slice = Bytes.new(CONFIG.uploads.magic_bytes.buffer_size, 0)
      bytes_read = 0
      bytes_to_read = slice.size
      @uploaded_file.body.each_byte do |byte|
        slice[bytes_read] = byte
        bytes_read += 1
        break if bytes_read == bytes_to_read
      end
      slice_for_magic_bytes = slice[0, bytes_read]

      if bytes_read == 0
        Log.trace &.emit("rejected empty file")
        raise EmptyFile.new
      end

      detect_extension(slice_for_magic_bytes)

      full_filename = @fileinfo.filename + @fileinfo.extension
      file_path = "#{CONFIG.storage.files}/#{full_filename}"

      if CONFIG.s3.enabled
        body = IO::Memory.new
        IO.copy(@uploaded_file.body, body)
        # Rewind the IO first so the S3 library can calculate the correct
        # sha256 sum
        # https://github.com/taylorfinnell/awscr-s3/issues/149#issuecomment-2925707541
        body.rewind
        @fileinfo.size = body.size
        Utils::S3::Client.as(Utils::S3::S3).upload(full_filename, body)
      else
        File.open(file_path, "wb") do |output|
          output.write(slice_for_magic_bytes)
          IO.copy(@uploaded_file.body, output)
          @fileinfo.size = output.size
        end
        generate_checksum(file_path)
      end
    end

    private def valid_extension?(extension : String) : Nil
      if CONFIG.uploads.blocked_extensions.includes?(extension.split(".")[1]?)
        raise ExtensionNotAllowed.new(extension)
      end
    end

    private def detect_extension(slice : Bytes) : Nil
      extension = Utils::MagicBytes.detect(slice)

      if extension
        valid_extension?(extension)
        @fileinfo.extension = extension
      else
        # Detect by filename if it wasn't detected by magic bytes
        extension = File.extname("#{@uploaded_file.filename}")
        valid_extension?(extension)
        @fileinfo.extension = extension
      end
    end

    private def track_ip_upload(ip_addr, uploaded_at)
      ip_info = IPInfo.new(ip: ip_addr, date: uploaded_at)
      exists = Database::IPS.insert(ip_info).rows_affected == 0
      Database::IPS.increase_count(ip_info) if exists
    end

    def process : Nil
      if filename = @uploaded_file.filename
        @fileinfo.original_filename = filename
      else
        Log.debug &.emit("No file provided by the user")
        raise NoFileProvided.new
      end

      @fileinfo.filename = Utils.generate_filename(@user_settings.filename_length)

      # control_v.png and control_v.gif are filenames that are used for files
      # uploaded using Chatterino, so we change the original filename to the
      # randomly generated one.
      if ["control_v.png", "control_v.gif"].includes?(@fileinfo.original_filename)
        @fileinfo.original_filename = @fileinfo.filename
      end

      writefile

      @fileinfo.ip = @ip_addr.to_s if CONFIG.uploads.log_ip_address

      if CONFIG.uploads.deletion.delete_key_length > 0
        @fileinfo.delete_key = Random.base58(CONFIG.uploads.deletion.delete_key_length)
      end

      if !CONFIG.thumbnail_generation.background_generation
        begin
          @fileinfo.thumbnail = Utils::Thumbnails.generate_thumbnail(@fileinfo.filename, @fileinfo.extension, false)
        rescue ex
          Log.error &.emit("an error ocurred when trying to generate a thumbnail", error: ex.message)
        end
      end

      begin
        Database::Files.insert(@fileinfo)
        if CONFIG.rate_limits.enabled
          track_ip_upload(@ip_addr.to_s, @fileinfo.uploaded_at)
        end
      rescue ex
        Log.error &.emit("an error ocurred when trying to insert the data into the DB", error: ex.message)
        raise DBError.new
      end
    end
  end
end
