require "../../spec_helper"

# src/routes/admin/delete_file.cr
describe "POST /-/api/admin/delete" do
  server = PatchyTest::Server.new { |port| PatchyTest.config_yml(port: port, admin_enabled: true, admin_api_key: "spec-key") }
  after_all { server.stop }

  image = PatchyTest.fixture("empty.jpg")

  it "deletes the files it was asked to delete" do
    upload = JSON.parse(server.upload([{"empty.jpg", image}]).body)
    id = upload["id"].as_s

    response = server.post("/-/api/admin/delete", body: %({"files":["#{id}"]}), headers: PatchyTest.json_headers("spec-key"))

    response.status_code.should eq(200)
    body = JSON.parse(response.body)
    body["successful"].as_i.should eq(1)
    body["successfulFiles"].as_a.should eq([JSON::Any.new(id)])
    server.stored_files.should be_empty
    server.raw_get("/-/file/#{id}.jpg").status.should eq(404)
  end

  it "reports unknown files as failed" do
    response = server.post("/-/api/admin/delete", body: %({"files":["NOPE"]}), headers: PatchyTest.json_headers("spec-key"))

    body = JSON.parse(response.body)
    body["successful"].as_i.should eq(0)
    body["failed"].as_i.should eq(1)
    body["failedFiles"].as_a.first.as_h.keys.should eq(["NOPE"])
  end
end
