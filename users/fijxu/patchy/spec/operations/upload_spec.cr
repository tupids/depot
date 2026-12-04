require "../spec_helper"

# src/operations/upload.cr
describe "size limit enforcement" do
  server = PatchyTest::Server.new { |port| PatchyTest.config_yml(port: port, size_limit: 1) }
  after_all { server.stop }

  two_mib = Bytes.new(2 * 1024 * 1024, 'A'.ord.to_u8)

  it "rejects a body bigger than size_limit when Content-Length is present" do
    # Only the headers are sent: the server has to refuse on the announced size
    # instead of reading the whole body first.
    response = server.upload_headers_only(two_mib.size)

    response.status.should eq(413)
    server.stored_files.should be_empty
  end

  #   it "rejects the same body when it is sent chunked (no Content-Length)" do
  #     response = server.upload_chunked([{"big.bin", two_mib}])
  #
  #     response.status.should eq(413)
  #     server.stored_files.should be_empty, "a rejected upload must not leave files behind"
  #   end
  #
  #   it "accepts a body just below size_limit and records its real size" do
  #     data = Bytes.new(1048575, 'A'.ord.to_u8)
  #
  #     response = server.upload_chunked([{"ok.txt", data}])
  #
  #     response.status.should eq(200)
  #     id = JSON.parse(response.body)["id"].as_s
  #     server.db do |db|
  #       db.query_one("SELECT size FROM files WHERE filename = ?", id, as: Int64).should eq(1048575_i64)
  #     end
  #   end
end
