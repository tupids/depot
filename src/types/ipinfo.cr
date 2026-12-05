struct IPInfo
  # Without this, this class will not be able to be used as `as: IPInfo` on
  # SQL queries
  include DB::Serializable
  include JSON::Serializable

  property ip : String
  property count : Int32
  property date : Int64

  def initialize(
    @ip = "",
    @count = 1,
    @date = 0,
  )
  end

  def to_tuple : Tuple(String, Int32, Int64)
    {% begin %}
      {
        {{ @type.instance_vars.map(&.name).splat }}
      }
    {% end %}
  end
end
