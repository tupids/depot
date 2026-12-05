require "../../spec_helper"

# src/routes/admin/fileinfo.cr
describe "POST /-/api/admin/fileinfo" do
  server = PatchyTest::Server.new { |port| PatchyTest.config_yml(port: port, admin_enabled: true, admin_api_key: "spec-key") }
  after_all { server.stop }

  image = PatchyTest.fixture("empty.jpg")

  it "returns the metadata of an uploaded file" do
    upload = JSON.parse(server.upload([{"empty.jpg", image}]).body)
    id = upload["id"].as_s

    response = server.post("/-/api/admin/fileinfo", body: %({"files":["#{id}"]}), headers: PatchyTest.json_headers("spec-key"))

    response.status_code.should eq(200)
    body = JSON.parse(response.body)
    body["successful"].as_i.should eq(1)
    body["successfulFiles"].as_h.keys.should eq([id])
  end

  it "reports unknown files as failed" do
    response = server.post("/-/api/admin/fileinfo", body: %({"files":["NOPE"]}), headers: PatchyTest.json_headers("spec-key"))

    body = JSON.parse(response.body)
    body["successful"].as_i.should eq(0)
    body["failed"].as_i.should eq(1)
    body["failedFiles"].as_a.should eq([JSON::Any.new("NOPE")])
  end

  it "rejects a body that is not json" do
    response = server.post("/-/api/admin/fileinfo", body: "not json", headers: PatchyTest.json_headers("spec-key"))

    response.status_code.should eq(400)
  end
end
