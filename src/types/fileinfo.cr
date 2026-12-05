struct Fileinfo
  # Without this, this class will not be able to be used as `as: Fileinfo` on
  # SQL queries
  include DB::Serializable
  include JSON::Serializable

  property original_filename : String
  property filename : String
  property extension : String
  property uploaded_at : Int64
  property checksum : String?
  property ip : String?
  property delete_key : String
  property thumbnail : String?
  property size : Int64?

  def initialize(
    @original_filename = "",
    @filename = "",
    @extension = "",
    @uploaded_at = 0,
    @checksum = nil,
    @ip = nil,
    @delete_key = "",
    @thumbnail = nil,
    @size = 0,
  )
  end

  def to_tuple : Tuple(String, String, String, Int64, String?, String?, String, String?, Int64?)
    {% begin %}
      {
        {{ @type.instance_vars.map(&.name).splat }}
      }
    {% end %}
  end
end
