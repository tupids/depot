# RunsOn's module needs an existing VPC with public subnets. One per availability zone lets it use
# spot capacity in any zone of the region.
{lib, ...}: let
  zones = 3;
in {
  data.aws_availability_zones.available.state = "available";

  resource.aws_vpc.runs_on = {
    cidr_block = "10.20.0.0/16";
    enable_dns_hostnames = true;
    enable_dns_support = true;
    tags.Name = "runs-on";
  };

  resource.aws_internet_gateway.runs_on = {
    vpc_id = "\${aws_vpc.runs_on.id}";
    tags.Name = "runs-on";
  };

  resource.aws_route_table.public = {
    vpc_id = "\${aws_vpc.runs_on.id}";
    tags.Name = "runs-on-public";
  };

  resource.aws_route.internet = {
    route_table_id = "\${aws_route_table.public.id}";
    destination_cidr_block = "0.0.0.0/0";
    gateway_id = "\${aws_internet_gateway.runs_on.id}";
  };

  resource.aws_subnet = lib.listToAttrs (map (i:
    lib.nameValuePair "public_${toString i}" {
      vpc_id = "\${aws_vpc.runs_on.id}";
      availability_zone = "\${data.aws_availability_zones.available.names[${toString i}]}";
      cidr_block = "10.20.${toString i}.0/24";
      map_public_ip_on_launch = true;
      tags.Name = "runs-on-public-${toString i}";
    }) (lib.range 0 (zones - 1)));

  resource.aws_route_table_association = lib.listToAttrs (map (i:
    lib.nameValuePair "public_${toString i}" {
      subnet_id = "\${aws_subnet.public_${toString i}.id}";
      route_table_id = "\${aws_route_table.public.id}";
    }) (lib.range 0 (zones - 1)));

  locals.public_subnet_ids = map (i: "\${aws_subnet.public_${toString i}.id}") (lib.range 0 (zones - 1));
}
